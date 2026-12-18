"""Entity Transformer Actor-Critic with factored autoregressive pointer heads."""

from __future__ import annotations

import json
import re
from dataclasses import dataclass
from typing import Any

import torch
import torch.nn.functional as F
from torch import nn

from balatro_rl import _core
from balatro_rl.rl.vec_env import (
    CARD_ACTION_VOCAB,
    CARD_STOP,
    NUM_OPS,
    OP_BUY_AND_USE_SHOP,
    OP_BUY_SHOP,
    OP_CONFIRM_PACK_TARGET,
    OP_DISCARD,
    OP_MOVE_JOKER,
    OP_PICK_PACK,
    OP_PLAY,
    OP_SELL_CONSUMABLE,
    OP_SELL_JOKER,
    OP_USE_CONSUMABLE,
)


@dataclass(frozen=True)
class ModelConfig:
    d_model: int = 192
    num_layers: int = 3
    num_heads: int = 6
    use_v3_features: bool = False
    num_value_bins: int = 1
    use_aux_heads: bool = False
    value_vmin: float = -2.0
    value_vmax: float = 4.0
    # Existing v3 checkpoints consumed simulated scores by default.
    use_lookahead: bool = True

    @property
    def lookahead_enabled(self) -> bool:
        return self.use_v3_features and self.use_lookahead

    def check_observation_mode(self, checkpoint: dict[str, Any]) -> None:
        saved = checkpoint.get("model_cfg") or checkpoint.get("config", {})
        if "use_v3_features" in saved:
            enabled = saved["use_v3_features"] and saved.get("use_lookahead", True)
            if enabled != self.lookahead_enabled:
                raise ValueError(
                    f"Checkpoint expects lookahead={enabled}, got {self.lookahead_enabled}. "
                    "Match the training config or use init_checkpoint for transfer."
                )


def symlog(x: torch.Tensor) -> torch.Tensor:
    return torch.sign(x) * torch.log1p(torch.abs(x))


def symexp(x: torch.Tensor) -> torch.Tensor:
    return torch.sign(x) * torch.expm1(torch.abs(x))


def distributional_value_loss(
    logits: torch.Tensor,
    returns: torch.Tensor,
    bin_centers: torch.Tensor,
) -> torch.Tensor:
    """Two-hot cross-entropy loss in symlog space over equally spaced bins."""
    k = bin_centers.shape[0]
    vmin = bin_centers[0]
    vmax = bin_centers[-1]
    delta = (vmax - vmin) / float(k - 1)
    target = symlog(returns.float()).clamp(vmin, vmax)
    pos = ((target - vmin) / delta).clamp(0.0, float(k - 1))
    low = torch.floor(pos).long().clamp(0, k - 1)
    high = (low + 1).clamp(0, k - 1)
    w_high = pos - low.float()
    w_low = 1.0 - w_high
    two_hot = torch.zeros((logits.shape[0], k), dtype=torch.float32, device=logits.device)
    two_hot.scatter_add_(1, low.unsqueeze(-1), w_low.unsqueeze(-1))
    two_hot.scatter_add_(1, high.unsqueeze(-1), w_high.unsqueeze(-1))
    log_probs = F.log_softmax(logits.float(), dim=-1)
    return -(two_hot * log_probs).sum(dim=-1).mean()


def _build_joker_catalog_table() -> torch.Tensor:
    """Build static [152, 8] Joker property lookup table from engine content catalog."""
    table = torch.zeros((152, 8), dtype=torch.float32)
    catalog = json.loads(_core.content_catalog_json())
    for entry in catalog.get("jokers", []):
        order = int(entry.get("order", 0))
        if not (1 <= order <= 150):
            continue
        cfg = entry.get("config") or {}
        raw = entry.get("raw") or ""
        effect = (entry.get("effect") or "").lower()
        table[order, 0] = float(entry.get("rarity", 1)) / 4.0
        table[order, 1] = float(entry.get("cost", 0)) / 20.0
        table[order, 2] = (
            1.0
            if ("chips" in cfg or "chip_mod" in cfg or "h_chips" in cfg or "chips" in effect)
            else 0.0
        )
        table[order, 3] = (
            1.0
            if ("mult" in cfg or "mult_mod" in cfg or "h_mult" in cfg or "mult" in effect)
            else 0.0
        )
        table[order, 4] = (
            1.0
            if (
                "Xmult" in cfg
                or "x_mult" in cfg
                or "Xmult_mod" in cfg
                or (bool(re.search(r"\bx\d|\bx\.", effect)) and "mult" in effect)
            )
            else 0.0
        )
        table[order, 5] = 1.0 if ("dollars" in cfg or "money" in cfg or "$" in effect) else 0.0
        table[order, 6] = 1.0 if "blueprint_compat = true" in raw else 0.0
        table[order, 7] = (
            1.0 if ("gains" in effect or "when" in effect or "each" in effect or "every" in effect) else 0.0
        )
    return table


def _macro_epsilon(obs: dict[str, torch.Tensor], eps: float) -> torch.Tensor | None:
    if eps <= 0.0 or "extra_global_ids" not in obs:
        return None
    return (obs["extra_global_ids"][:, 3] > 0).float() * eps


def _masked_categorical(
    logits: torch.Tensor,
    mask: torch.Tensor,
    action: torch.Tensor | None = None,
    deterministic: bool = False,
    explore_eps: torch.Tensor | None = None,
) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
    """Compute float32 masked categorical action, log-prob, and entropy safely."""
    logits_f = logits.float()
    mask_b = mask.bool()
    active = mask_b.any(dim=-1)
    safe_mask = mask_b.clone()
    if not active.all():
        safe_mask[~active, 0] = True

    masked_logits = logits_f.masked_fill(~safe_mask, -1.0e9)
    log_probs = F.log_softmax(masked_logits, dim=-1)
    if explore_eps is not None and not deterministic:
        # Sampling, replay and entropy must all use the same masked mixture.
        eps = explore_eps.clamp(0.0, 1.0).unsqueeze(-1)
        count = safe_mask.sum(dim=-1, keepdim=True).float()
        mixed = torch.logaddexp(log_probs + torch.log1p(-eps), torch.log(eps / count))
        log_probs = mixed.masked_fill(~safe_mask, -1.0e9)
    probs = log_probs.exp()
    safe_lp = torch.where(safe_mask, log_probs, torch.zeros_like(log_probs))
    entropy = -(probs * safe_lp).sum(dim=-1) * active.float()

    if action is None:
        if deterministic:
            picked = masked_logits.argmax(dim=-1)
        else:
            picked = torch.multinomial(probs, num_samples=1).squeeze(-1)
    else:
        picked = action.long()

    safe_idx = picked.clamp(0, logits_f.size(-1) - 1)
    picked_lp = log_probs.gather(-1, safe_idx.unsqueeze(-1)).squeeze(-1) * active.float()
    return picked, picked_lp, entropy


def _card_target_specs(
    obs: dict[str, torch.Tensor],
    op_type: torch.Tensor,
    slot_primary: torch.Tensor,
) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
    """Return (card_active, min_c, max_c, is_aura, forced_slot) for batch items."""
    bsz = op_type.shape[0]
    batch_idx = torch.arange(bsz, device=op_type.device)

    is_play_discard = (op_type == OP_PLAY) | (op_type == OP_DISCARD)
    is_use_cons = op_type == OP_USE_CONSUMABLE
    is_pack_tgt = op_type == OP_CONFIRM_PACK_TARGET
    needs_card = is_play_discard | is_use_cons | is_pack_tgt

    cons_slot = slot_primary.clamp(0, 7)
    cons_bounds = obs["cons_target_bounds"][batch_idx, cons_slot]
    cons_aura = obs["cons_aura_mask"][batch_idx, cons_slot]

    zeros = torch.zeros_like(op_type)
    min_c = torch.where(
        is_play_discard,
        torch.ones_like(op_type),
        torch.where(
            is_use_cons,
            cons_bounds[:, 0],
            torch.where(is_pack_tgt, obs["pending_target_bounds"][:, 0], zeros),
        ),
    )
    max_c = torch.where(
        is_play_discard,
        torch.full_like(op_type, 5),
        torch.where(
            is_use_cons,
            cons_bounds[:, 1],
            torch.where(is_pack_tgt, obs["pending_target_bounds"][:, 1], zeros),
        ),
    )
    is_aura = torch.where(
        is_use_cons,
        cons_aura,
        torch.where(is_pack_tgt, obs["pending_is_aura"], torch.zeros_like(cons_aura)),
    )
    forced_slot = torch.where(is_play_discard, obs["forced_card_slot"], torch.full_like(op_type, -1))
    card_active = needs_card & (max_c > 0)
    return card_active, min_c, max_c, is_aura, forced_slot


def _step_card_mask(
    step_idx: int,
    card_active: torch.Tensor,
    min_c: torch.Tensor,
    max_c: torch.Tensor,
    is_aura: torch.Tensor,
    forced_slot: torch.Tensor,
    chosen_mask: torch.Tensor,
    stopped: torch.Tensor,
    forced_picked: torch.Tensor,
    hand_present: torch.Tensor,
    hand_aura_ok: torch.Tensor,
) -> tuple[torch.Tensor, torch.Tensor]:
    """Compute exact (B, 17) card mask and (B,) active flag for autoregressive pick step."""
    bsz = card_active.shape[0]
    device = card_active.device

    step_active = (~stopped) & card_active & (step_idx < max_c)
    elig = hand_present & (~chosen_mask)
    elig = torch.where(is_aura.unsqueeze(1), elig & hand_aura_ok, elig)

    has_forced = forced_slot >= 0
    must_force_now = step_active & has_forced & (~forced_picked) & (step_idx == (max_c - 1))
    if must_force_now.any():
        forced_oh = torch.zeros_like(elig)
        batch_idx = torch.arange(bsz, device=device)
        valid_f = has_forced & hand_present[batch_idx, forced_slot.clamp(0, 15)]
        forced_oh[batch_idx[valid_f], forced_slot[valid_f]] = True
        elig = torch.where(must_force_now.unsqueeze(1), forced_oh, elig)

    forced_blocks_stop = has_forced & (~forced_picked)
    no_elig = elig.sum(dim=-1) == 0
    can_stop = step_active & (((step_idx >= min_c) & (~forced_blocks_stop)) | no_elig)

    mask = torch.cat([elig, can_stop.unsqueeze(1)], dim=-1)
    mask = mask & step_active.unsqueeze(1)
    return mask, step_active


def _update_card_loop_state(
    picked: torch.Tensor,
    step_active: torch.Tensor,
    forced_slot: torch.Tensor,
    chosen_mask: torch.Tensor,
    stopped: torch.Tensor,
    forced_picked: torch.Tensor,
) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
    bsz = picked.shape[0]
    is_stop = picked == CARD_STOP
    stopped_next = stopped | (~step_active) | is_stop

    picked_card = step_active & (~is_stop)
    chosen_next = chosen_mask.clone()
    if picked_card.any():
        b_sel = torch.arange(bsz, device=picked.device)[picked_card]
        c_sel = picked[picked_card].clamp(0, 15)
        chosen_next[b_sel, c_sel] = True

    forced_now = picked_card & (forced_slot >= 0) & (picked == forced_slot)
    forced_next = forced_picked | forced_now
    return chosen_next, stopped_next, forced_next


def compute_card_step_masks(
    obs: dict[str, torch.Tensor],
    op_type: torch.Tensor,
    slot_primary: torch.Tensor,
    target_cards: torch.Tensor,
) -> torch.Tensor:
    """Reconstruct exact (B, 5, 17) card masks for offline / heuristic actions."""
    bsz = op_type.shape[0]
    device = op_type.device
    card_active, min_c, max_c, is_aura, forced_slot = _card_target_specs(
        obs, op_type, slot_primary
    )
    hand_present = obs["hand_present"]
    hand_aura_ok = obs["hand_aura_ok"]

    chosen_mask = torch.zeros((bsz, 16), dtype=torch.bool, device=device)
    stopped = ~card_active
    forced_picked = torch.zeros((bsz,), dtype=torch.bool, device=device)

    masks = torch.zeros((bsz, 5, CARD_ACTION_VOCAB), dtype=torch.bool, device=device)
    for k in range(5):
        step_mask, step_active = _step_card_mask(
            k,
            card_active,
            min_c,
            max_c,
            is_aura,
            forced_slot,
            chosen_mask,
            stopped,
            forced_picked,
            hand_present,
            hand_aura_ok,
        )
        masks[:, k, :] = step_mask
        chosen_mask, stopped, forced_picked = _update_card_loop_state(
            target_cards[:, k], step_active, forced_slot, chosen_mask, stopped, forced_picked
        )
    return masks


class BalatroActorCritic(nn.Module):
    """Entity Transformer Actor-Critic with factored attention pointer heads."""

    def __init__(self, cfg: ModelConfig | None = None) -> None:
        super().__init__()
        self.cfg = cfg or ModelConfig()
        d = self.cfg.d_model

        # Shared categorical embeddings across entity tokens
        self.deck_emb = nn.Embedding(16, 16)
        self.boss_emb = nn.Embedding(29, 24)
        self.tag_emb = nn.Embedding(25, 16)
        self.joker_emb = nn.Embedding(152, 48, padding_idx=0)
        self.cons_emb = nn.Embedding(53, 32, padding_idx=0)
        self.rank_emb = nn.Embedding(15, 24, padding_idx=0)
        self.suit_emb = nn.Embedding(6, 12, padding_idx=0)
        self.enh_emb = nn.Embedding(10, 16, padding_idx=0)
        self.edition_emb = nn.Embedding(6, 12, padding_idx=0)
        self.seal_emb = nn.Embedding(6, 12, padding_idx=0)

        # Disjoint shop/pack embeddings:
        # 0=pad, 1..150 joker, 151..202 cons, 203..217 pack, 218..249 voucher, 250..254 card seal
        self.shop_cat_emb = nn.Embedding(6, 16, padding_idx=0)
        self.shop_content_emb = nn.Embedding(256, 48, padding_idx=0)
        self.register_buffer(
            "_shop_cat_offsets",
            torch.tensor([0, 0, 150, 202, 217, 250], dtype=torch.long),
            persistent=False,
        )

        # Global token projection: 96 + 25 + 16 + 24 + 16 + 16 + 32 + 24 + 32 = 281 (+97 in v3 = 378)
        global_in = 96 + 25 + 16 + 24 + 16 + 16 + 32 + 24 + 32
        # Hand token projection: 24 + 12 + 16 + 12 + 12 + 6 = 82 (+4 in v3 = 86)
        hand_in = 82
        # Joker token projection: 48 + 12 + 10 = 70 (+60 in v3 = 130)
        joker_in = 70
        # Shop/pack shared projection: 16 + 48 + 12 + 24 + 12 + 16 + 7 = 135 (+8 in v3 = 143)
        shop_in = 135

        if self.cfg.use_v3_features:
            self.hand_type_emb = nn.Embedding(14, 16, padding_idx=0)
            self.stake_emb = nn.Embedding(9, 8, padding_idx=0)
            self.register_buffer("_joker_catalog", _build_joker_catalog_table(), persistent=False)
            global_in += 40 + 32 + 16 + 8 + 1
            hand_in += 4
            joker_in += 24 + 12 + 16 + 8
            shop_in += 8

        self.global_proj = nn.Sequential(nn.Linear(global_in, d), nn.GELU(), nn.Linear(d, d))
        self.hand_proj = nn.Sequential(nn.Linear(hand_in, d), nn.GELU(), nn.Linear(d, d))
        self.joker_proj = nn.Sequential(nn.Linear(joker_in, d), nn.GELU(), nn.Linear(d, d))
        self.joker_pos_emb = nn.Embedding(16, d)

        # Consumable token projection: 32 + 12 + 5 = 49
        self.cons_proj = nn.Sequential(nn.Linear(49, d), nn.GELU(), nn.Linear(d, d))
        self.shop_proj = nn.Sequential(nn.Linear(shop_in, d), nn.GELU(), nn.Linear(d, d))

        # Entity type embeddings: 0=global, 1=hand, 2=joker, 3=cons, 4=shop, 5=pack
        self.type_emb = nn.Embedding(6, d)

        enc_layer = nn.TransformerEncoderLayer(
            d_model=d,
            nhead=self.cfg.num_heads,
            dim_feedforward=d * 4,
            dropout=0.0,
            activation="gelu",
            batch_first=True,
            norm_first=True,
        )
        self.encoder = nn.TransformerEncoder(
            enc_layer,
            num_layers=self.cfg.num_layers,
            enable_nested_tensor=False,
        )
        self.out_norm = nn.LayerNorm(d)

        # Critic, optional auxiliary heads & op heads
        self.value_head = nn.Sequential(
            nn.Linear(d, d), nn.GELU(), nn.Linear(d, self.cfg.num_value_bins)
        )
        if self.cfg.num_value_bins > 1:
            self.register_buffer(
                "value_bin_centers",
                torch.linspace(
                    float(self.cfg.value_vmin),
                    float(self.cfg.value_vmax),
                    int(self.cfg.num_value_bins),
                    dtype=torch.float32,
                ),
                persistent=False,
            )
        self.aux_head = (
            nn.Sequential(nn.Linear(d, d), nn.GELU(), nn.Linear(d, 3))
            if self.cfg.use_aux_heads
            else None
        )
        self.op_head = nn.Sequential(nn.Linear(d, d), nn.GELU(), nn.Linear(d, NUM_OPS))

        # Pointer query heads
        self.op_emb = nn.Embedding(NUM_OPS, d)
        self.slot1_query = nn.Sequential(nn.Linear(d * 2, d), nn.GELU(), nn.Linear(d, d))
        self.slot1_shop_key = nn.Linear(d, d)
        self.slot1_joker_key = nn.Linear(d, d)
        self.slot1_cons_key = nn.Linear(d, d)
        self.slot1_pack_key = nn.Linear(d, d)

        self.slot2_query = nn.Sequential(nn.Linear(d * 2, d), nn.GELU(), nn.Linear(d, d))
        self.slot2_joker_key = nn.Linear(d, d)

        # Autoregressive card selection pointer (GRU over [H_hand, STOP])
        self.card_ctx_proj = nn.Sequential(nn.Linear(d * 2, d), nn.GELU(), nn.Linear(d, d))
        self.card_gru = nn.GRUCell(d, d)
        self.card_hand_key = nn.Linear(d, d)
        self.card_stop_key = nn.Parameter(torch.randn(d) * 0.02)
        self.card_stop_emb = nn.Parameter(torch.randn(d) * 0.02)
        self._inv_sqrt_d = d ** -0.5
        self._compiled_encoder: list[Any] = []

    def compile_encoder(self, mode: str = "default") -> bool:
        """Compile only the Transformer backbone so state_dict() keys remain unchanged."""
        try:
            self._compiled_encoder = [torch.compile(self.encoder, mode=mode)]
            return True
        except (RuntimeError, TypeError, ValueError, OSError):
            self._compiled_encoder = []
            return False

    def _encode_shop_or_pack(
        self, ids: torch.Tensor, scalars: torch.Tensor
    ) -> torch.Tensor:
        if scalars.shape[-1] < 7:
            pad = torch.zeros(
                (*scalars.shape[:-1], 7 - scalars.shape[-1]),
                dtype=scalars.dtype,
                device=scalars.device,
            )
            scalars = torch.cat([scalars, pad], dim=-1)

        cat = ids[..., 0].clamp(0, 5)
        content = ids[..., 1].clamp(0, 151)
        offsets = self._shop_cat_offsets[cat]
        joint_content = torch.where(cat > 0, (offsets + content).clamp(0, 255), 0)

        parts = [
            self.shop_cat_emb(cat),
            self.shop_content_emb(joint_content),
            self.edition_emb(ids[..., 2].clamp(0, 5)),
            self.rank_emb(ids[..., 3].clamp(0, 14)),
            self.suit_emb(ids[..., 4].clamp(0, 5)),
            self.enh_emb(ids[..., 5].clamp(0, 9)),
            scalars,
        ]
        if self.cfg.use_v3_features:
            is_joker = (cat == 1).unsqueeze(-1).float()
            joker_idx = torch.where(cat == 1, content, torch.zeros_like(content))
            parts.append(self._joker_catalog[joker_idx] * is_joker)
        feats = torch.cat(parts, dim=-1)
        return self.shop_proj(feats)

    def predict_value(self, cls_out: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        raw = self.value_head(cls_out)
        if self.cfg.num_value_bins <= 1:
            v = raw.squeeze(-1)
            return v, v
        probs = F.softmax(raw.float(), dim=-1)
        symlog_v = (probs * self.value_bin_centers.to(probs.dtype)).sum(dim=-1)
        return symexp(symlog_v), raw

    def encode(
        self, obs: dict[str, torch.Tensor]
    ) -> tuple[torch.Tensor, dict[str, torch.Tensor]]:
        bsz = obs["global_scalars"].shape[0]
        device = obs["global_scalars"].device

        g_ids = obs["global_ids"]
        g_parts = [
            obs["global_scalars"],
            obs["deck_summary"],
            self.deck_emb(g_ids[:, 0].clamp(0, 15)),
            self.boss_emb(g_ids[:, 1].clamp(0, 28)),
            self.tag_emb(g_ids[:, 2].clamp(0, 24)),
            self.tag_emb(g_ids[:, 3].clamp(0, 24)),
            obs["vouchers_mask"],
            obs["tags_count"],
            self.cons_emb(obs["pending_target_id"].clamp(0, 52)),
        ]
        if self.cfg.use_v3_features:
            ega = obs["extra_global_ids"]
            g_parts.extend(
                [
                    obs["extra_global_scalars"],
                    self.cons_emb(ega[:, 0].clamp(0, 52)),
                    self.hand_type_emb(ega[:, 1].clamp(0, 13)),
                    self.stake_emb(ega[:, 2].clamp(0, 8)),
                    (ega[:, 3] > 0).float().unsqueeze(-1),
                ]
            )
        g_feat = torch.cat(g_parts, dim=-1)
        h_global = self.global_proj(g_feat).unsqueeze(1)  # (B, 1, D)

        hi = obs["hand_ids"]
        h_parts = [
            self.rank_emb(hi[..., 0].clamp(0, 14)),
            self.suit_emb(hi[..., 1].clamp(0, 5)),
            self.enh_emb(hi[..., 2].clamp(0, 9)),
            self.edition_emb(hi[..., 3].clamp(0, 5)),
            self.seal_emb(hi[..., 4].clamp(0, 5)),
            obs["hand_scalars"],
        ]
        if self.cfg.use_v3_features:
            h_parts.append(obs["hand_extra_scalars"])
        h_feat = torch.cat(h_parts, dim=-1)
        h_hand = self.hand_proj(h_feat)  # (B, 16, D)

        ji = obs["joker_ids"]
        j_pos = torch.arange(16, device=device).unsqueeze(0).expand(bsz, 16)
        j_id_clamped = ji[..., 0].clamp(0, 151)
        j_parts = [
            self.joker_emb(j_id_clamped),
            self.edition_emb(ji[..., 1].clamp(0, 5)),
            obs["joker_scalars"],
        ]
        if self.cfg.use_v3_features:
            jti = obs["joker_target_ids"]
            j_parts.extend(
                [
                    self.rank_emb(jti[..., 0].clamp(0, 14)),
                    self.suit_emb(jti[..., 1].clamp(0, 5)),
                    self.hand_type_emb(jti[..., 2].clamp(0, 13)),
                    self._joker_catalog[j_id_clamped],
                ]
            )
        j_feat = torch.cat(j_parts, dim=-1)
        h_joker = self.joker_proj(j_feat) + self.joker_pos_emb(j_pos)  # (B, 16, D)

        ci = obs["cons_ids"]
        c_feat = torch.cat(
            [
                self.cons_emb(ci[..., 0].clamp(0, 52)),
                self.edition_emb(ci[..., 1].clamp(0, 5)),
                obs["cons_scalars"],
            ],
            dim=-1,
        )
        h_cons = self.cons_proj(c_feat)  # (B, 8, D)

        h_shop = self._encode_shop_or_pack(obs["shop_ids"], obs["shop_scalars"])  # (B, 16, D)
        h_pack = self._encode_shop_or_pack(obs["pack_ids"], obs["pack_scalars"])  # (B, 5, D)

        # Add entity type embeddings
        h_global = h_global + self.type_emb(torch.zeros((1, 1), dtype=torch.long, device=device))
        h_hand = h_hand + self.type_emb(torch.full((1, 16), 1, dtype=torch.long, device=device))
        h_joker = h_joker + self.type_emb(torch.full((1, 16), 2, dtype=torch.long, device=device))
        h_cons = h_cons + self.type_emb(torch.full((1, 8), 3, dtype=torch.long, device=device))
        h_shop = h_shop + self.type_emb(torch.full((1, 16), 4, dtype=torch.long, device=device))
        h_pack = h_pack + self.type_emb(torch.full((1, 5), 5, dtype=torch.long, device=device))

        tokens = torch.cat([h_global, h_hand, h_joker, h_cons, h_shop, h_pack], dim=1)  # (B, 62, D)

        valid_global = torch.ones((bsz, 1), dtype=torch.bool, device=device)
        valid_hand = obs["hand_scalars"][..., 0] > 0.5
        valid_joker = obs["joker_scalars"][..., 0] > 0.5
        valid_cons = obs["cons_scalars"][..., 0] > 0.5
        valid_shop = obs["shop_scalars"][..., 0] > 0.5
        valid_pack = obs["pack_scalars"][..., 0] > 0.5

        pad_mask = ~torch.cat(
            [valid_global, valid_hand, valid_joker, valid_cons, valid_shop, valid_pack], dim=1
        )
        enc_fn = self._compiled_encoder[0] if self._compiled_encoder else self.encoder
        enc = self.out_norm(enc_fn(tokens, src_key_padding_mask=pad_mask))

        cls_out = enc[:, 0, :]
        entities = {
            "hand": enc[:, 1:17, :],
            "joker": enc[:, 17:33, :],
            "cons": enc[:, 33:41, :],
            "shop": enc[:, 41:57, :],
            "pack": enc[:, 57:62, :],
        }
        return cls_out, entities

    def _slot1_logits_and_mask(
        self,
        obs: dict[str, torch.Tensor],
        q_slot1: torch.Tensor,
        entities: dict[str, torch.Tensor],
        op_type: torch.Tensor,
    ) -> tuple[torch.Tensor, torch.Tensor]:
        bsz = op_type.shape[0]
        device = op_type.device
        scale = self._inv_sqrt_d

        shop_l = torch.bmm(self.slot1_shop_key(entities["shop"]), q_slot1.unsqueeze(-1)).squeeze(-1)
        joker_l = torch.bmm(self.slot1_joker_key(entities["joker"]), q_slot1.unsqueeze(-1)).squeeze(-1)
        cons_l = torch.bmm(self.slot1_cons_key(entities["cons"]), q_slot1.unsqueeze(-1)).squeeze(-1)
        pack_l = torch.bmm(self.slot1_pack_key(entities["pack"]), q_slot1.unsqueeze(-1)).squeeze(-1)

        cons_l_pad = F.pad(cons_l, (0, 8), value=-1.0e9)
        pack_l_pad = F.pad(pack_l, (0, 11), value=-1.0e9)
        zero_l = torch.zeros((bsz, 16), dtype=shop_l.dtype, device=device)

        is_buy = op_type == OP_BUY_SHOP
        is_buy_use = op_type == OP_BUY_AND_USE_SHOP
        is_sell_j = op_type == OP_SELL_JOKER
        is_move_j = op_type == OP_MOVE_JOKER
        is_sell_c = op_type == OP_SELL_CONSUMABLE
        is_use_c = op_type == OP_USE_CONSUMABLE
        is_pack = op_type == OP_PICK_PACK

        use_shop = is_buy | is_buy_use
        use_joker = is_sell_j | is_move_j
        use_cons = is_sell_c | is_use_c

        logits = torch.where(
            use_shop.unsqueeze(1),
            shop_l,
            torch.where(
                use_joker.unsqueeze(1),
                joker_l,
                torch.where(
                    use_cons.unsqueeze(1),
                    cons_l_pad,
                    torch.where(is_pack.unsqueeze(1), pack_l_pad, zero_l),
                ),
            ),
        ) * scale

        cons_sell_pad = F.pad(obs["cons_sell_mask"], (0, 8), value=False)
        cons_use_pad = F.pad(obs["cons_use_mask"], (0, 8), value=False)
        pack_pad = F.pad(obs["pack_pick_mask"], (0, 11), value=False)
        false_mask = torch.zeros((bsz, 16), dtype=torch.bool, device=device)

        mask = false_mask
        mask = torch.where(is_buy.unsqueeze(1), obs["shop_buy_mask"], mask)
        mask = torch.where(is_buy_use.unsqueeze(1), obs["shop_buy_use_mask"], mask)
        mask = torch.where(is_sell_j.unsqueeze(1), obs["joker_sell_mask"], mask)
        mask = torch.where(is_move_j.unsqueeze(1), obs["joker_move_src_mask"], mask)
        mask = torch.where(is_sell_c.unsqueeze(1), cons_sell_pad, mask)
        mask = torch.where(is_use_c.unsqueeze(1), cons_use_pad, mask)
        mask = torch.where(is_pack.unsqueeze(1), pack_pad, mask)
        return logits, mask

    def _slot2_logits_and_mask(
        self,
        obs: dict[str, torch.Tensor],
        q_slot1: torch.Tensor,
        entities: dict[str, torch.Tensor],
        op_type: torch.Tensor,
        slot_primary: torch.Tensor,
    ) -> tuple[torch.Tensor, torch.Tensor]:
        bsz = op_type.shape[0]
        device = op_type.device
        batch_idx = torch.arange(bsz, device=device)

        src_joker = entities["joker"][batch_idx, slot_primary.clamp(0, 15)]
        q2 = self.slot2_query(torch.cat([q_slot1, src_joker], dim=-1))
        logits = (
            torch.bmm(self.slot2_joker_key(entities["joker"]), q2.unsqueeze(-1)).squeeze(-1)
            * self._inv_sqrt_d
        )

        is_move = op_type == OP_MOVE_JOKER
        mask = obs["joker_move_dst_mask"].clone()
        mask[batch_idx, slot_primary.clamp(0, 15)] = False
        mask = mask & is_move.unsqueeze(1)
        return logits, mask

    def _card_step_logits(
        self, h_step: torch.Tensor, hand_keys: torch.Tensor
    ) -> torch.Tensor:
        hand_l = torch.bmm(hand_keys, h_step.unsqueeze(-1)).squeeze(-1)
        stop_l = torch.matmul(h_step, self.card_stop_key).unsqueeze(-1)
        return torch.cat([hand_l, stop_l], dim=-1) * self._inv_sqrt_d

    def _card_init_state(
        self,
        cls_out: torch.Tensor,
        entities: dict[str, torch.Tensor],
        op_type: torch.Tensor,
        slot_primary: torch.Tensor,
    ) -> tuple[torch.Tensor, torch.Tensor]:
        bsz = op_type.shape[0]
        device = op_type.device
        batch_idx = torch.arange(bsz, device=device)
        op_feat = self.op_emb(op_type.clamp(0, NUM_OPS - 1))
        cons_feat = entities["cons"][batch_idx, slot_primary.clamp(0, 7)]
        is_cons = op_type == OP_USE_CONSUMABLE
        ctx = op_feat + torch.where(is_cons.unsqueeze(1), cons_feat, torch.zeros_like(cons_feat))
        h = self.card_ctx_proj(torch.cat([cls_out, ctx], dim=-1))
        hand_keys = self.card_hand_key(entities["hand"])
        return h, hand_keys

    def act(
        self,
        obs: dict[str, torch.Tensor],
        deterministic: bool = False,
        macro_explore_eps: float = 0.0,
    ) -> tuple[
        dict[str, torch.Tensor],
        torch.Tensor,
        dict[str, torch.Tensor],
        torch.Tensor,
        torch.Tensor,
    ]:
        cls_out, entities = self.encode(obs)
        bsz = cls_out.shape[0]
        device = cls_out.device
        value, _ = self.predict_value(cls_out)

        macro_eps_vec = _macro_epsilon(obs, macro_explore_eps)

        op_logits = self.op_head(cls_out)
        op_type, lp_op, ent_op = _masked_categorical(
            op_logits,
            obs["op_mask"],
            deterministic=deterministic,
            explore_eps=macro_eps_vec,
        )

        q_slot1 = self.slot1_query(torch.cat([cls_out, self.op_emb(op_type)], dim=-1))
        s1_logits, s1_mask = self._slot1_logits_and_mask(obs, q_slot1, entities, op_type)
        s1_has = s1_mask.any(dim=-1)
        slot_primary, lp_s1, ent_s1 = _masked_categorical(
            s1_logits,
            s1_mask,
            deterministic=deterministic,
            explore_eps=macro_eps_vec,
        )
        slot_primary = torch.where(s1_has, slot_primary, torch.zeros_like(slot_primary))

        s2_logits, s2_mask = self._slot2_logits_and_mask(
            obs, q_slot1, entities, op_type, slot_primary
        )
        s2_has = s2_mask.any(dim=-1)
        slot_secondary, lp_s2, _ = _masked_categorical(
            s2_logits, s2_mask, deterministic=deterministic
        )
        slot_secondary = torch.where(s2_has, slot_secondary, torch.zeros_like(slot_secondary))

        card_active, min_c, max_c, is_aura, forced_slot = _card_target_specs(
            obs, op_type, slot_primary
        )
        hand_present = obs["hand_present"]
        hand_aura_ok = obs["hand_aura_ok"]

        chosen_mask = torch.zeros((bsz, 16), dtype=torch.bool, device=device)
        stopped = ~card_active
        forced_picked = torch.zeros((bsz,), dtype=torch.bool, device=device)

        h, hand_keys = self._card_init_state(cls_out, entities, op_type, slot_primary)
        cards = torch.full((bsz, 5), CARD_STOP, dtype=torch.long, device=device)
        card_step_masks = torch.zeros((bsz, 5, CARD_ACTION_VOCAB), dtype=torch.bool, device=device)
        lp_cards = torch.zeros((bsz,), dtype=torch.float32, device=device)
        ent_cards = torch.zeros((bsz,), dtype=torch.float32, device=device)

        batch_idx = torch.arange(bsz, device=device)
        for k in range(5):
            step_mask, step_active = _step_card_mask(
                k,
                card_active,
                min_c,
                max_c,
                is_aura,
                forced_slot,
                chosen_mask,
                stopped,
                forced_picked,
                hand_present,
                hand_aura_ok,
            )
            card_step_masks[:, k, :] = step_mask
            c_logits = self._card_step_logits(h, hand_keys)
            c_pick, lp_c, ent_c = _masked_categorical(
                c_logits, step_mask, deterministic=deterministic
            )
            c_pick = torch.where(step_active, c_pick, torch.full_like(c_pick, CARD_STOP))
            cards[:, k] = c_pick
            lp_cards = lp_cards + lp_c
            ent_cards = ent_cards + ent_c

            chosen_mask, stopped, forced_picked = _update_card_loop_state(
                c_pick, step_active, forced_slot, chosen_mask, stopped, forced_picked
            )
            if k < 4 and step_active.any():
                picked_is_stop = c_pick >= 16
                sel_hand = entities["hand"][batch_idx, c_pick.clamp(0, 15)]
                stop_e = self.card_stop_emb.unsqueeze(0).expand(bsz, -1)
                step_inp = torch.where(picked_is_stop.unsqueeze(1), stop_e, sel_hand)
                h = self.card_gru(step_inp.to(h.dtype), h)

        total_lp = lp_op + lp_s1 + lp_s2 + lp_cards
        actions = {
            "op_type": op_type,
            "slot_primary": slot_primary,
            "slot_secondary": slot_secondary,
            "cards": cards,
        }
        ent_slot = torch.where(op_type == OP_MOVE_JOKER, torch.zeros_like(ent_s1), ent_s1)
        entropies = {
            "op": ent_op,
            "slot": ent_slot,
            "card": ent_cards,
        }
        return actions, total_lp, entropies, value, card_step_masks

    def evaluate_actions(
        self,
        obs: dict[str, torch.Tensor],
        actions: dict[str, torch.Tensor],
        card_step_masks: torch.Tensor,
        with_acc: bool = False,
        *,
        macro_explore_eps: float = 0.0,
    ) -> tuple[torch.Tensor, dict[str, torch.Tensor], torch.Tensor, dict[str, torch.Tensor]]:
        cls_out, entities = self.encode(obs)
        bsz = cls_out.shape[0]
        device = cls_out.device
        value, value_raw = self.predict_value(cls_out)

        op_type = actions["op_type"].long()
        slot_primary = actions["slot_primary"].long()
        slot_secondary = actions["slot_secondary"].long()
        target_cards = actions["cards"].long()

        op_logits = self.op_head(cls_out)
        macro_eps_vec = _macro_epsilon(obs, macro_explore_eps)
        _, lp_op, ent_op = _masked_categorical(
            op_logits, obs["op_mask"], action=op_type, explore_eps=macro_eps_vec
        )

        q_slot1 = self.slot1_query(
            torch.cat([cls_out, self.op_emb(op_type.clamp(0, NUM_OPS - 1))], dim=-1)
        )
        s1_logits, s1_mask = self._slot1_logits_and_mask(obs, q_slot1, entities, op_type)
        _, lp_s1, ent_s1 = _masked_categorical(
            s1_logits, s1_mask, action=slot_primary, explore_eps=macro_eps_vec
        )

        s2_logits, s2_mask = self._slot2_logits_and_mask(
            obs, q_slot1, entities, op_type, slot_primary
        )
        _, lp_s2, _ = _masked_categorical(s2_logits, s2_mask, action=slot_secondary)

        h, hand_keys = self._card_init_state(cls_out, entities, op_type, slot_primary)
        lp_cards = torch.zeros((bsz,), dtype=torch.float32, device=device)
        ent_cards = torch.zeros((bsz,), dtype=torch.float32, device=device)

        card_steps_total = 0.0
        card_steps_correct = 0.0
        batch_idx = torch.arange(bsz, device=device)
        for k in range(5):
            step_mask = card_step_masks[:, k, :]
            step_active = step_mask.any(dim=-1)
            c_logits = self._card_step_logits(h, hand_keys)
            _, lp_c, ent_c = _masked_categorical(
                c_logits, step_mask, action=target_cards[:, k]
            )
            lp_cards = lp_cards + lp_c
            ent_cards = ent_cards + ent_c

            if with_acc and step_active.any():
                c_greedy = c_logits.float().masked_fill(~step_mask, -1.0e9).argmax(dim=-1)
                card_steps_correct += (
                    (c_greedy[step_active] == target_cards[step_active, k]).float().sum().item()
                )
                card_steps_total += float(step_active.sum().item())

            if k < 4 and step_active.any():
                c_pick = target_cards[:, k]
                picked_is_stop = c_pick >= 16
                sel_hand = entities["hand"][batch_idx, c_pick.clamp(0, 15)]
                stop_e = self.card_stop_emb.unsqueeze(0).expand(bsz, -1)
                step_inp = torch.where(picked_is_stop.unsqueeze(1), stop_e, sel_hand)
                h = self.card_gru(step_inp.to(h.dtype), h)

        total_lp = lp_op + lp_s1 + lp_s2 + lp_cards
        ent_slot = torch.where(op_type == OP_MOVE_JOKER, torch.zeros_like(ent_s1), ent_s1)
        entropies = {
            "op": ent_op,
            "slot": ent_slot,
            "card": ent_cards,
        }
        details: dict[str, torch.Tensor] = {
            "lp_op": lp_op,
            "lp_slot": lp_s1 + lp_s2,
            "lp_card": lp_cards,
        }
        if self.cfg.num_value_bins > 1:
            details["value_logits"] = value_raw
        if self.aux_head is not None:
            details["aux_pred"] = self.aux_head(cls_out)
        if with_acc:
            with torch.no_grad():
                op_greedy = op_logits.float().masked_fill(~obs["op_mask"], -1.0e9).argmax(dim=-1)
                op_acc = (op_greedy == op_type).float().mean()
                s1_has = s1_mask.any(dim=-1)
                if s1_has.any():
                    s1_greedy = s1_logits.float().masked_fill(~s1_mask, -1.0e9).argmax(dim=-1)
                    slot_acc = (s1_greedy[s1_has] == slot_primary[s1_has]).float().mean()
                else:
                    slot_acc = torch.tensor(1.0, device=device)
                card_acc_val = (
                    (card_steps_correct / card_steps_total) if card_steps_total > 0 else 1.0
                )
                details["op_acc"] = op_acc
                details["slot_acc"] = slot_acc
                details["card_acc"] = torch.tensor(card_acc_val, device=device)
        return total_lp, entropies, value, details

    def bc_loss(
        self,
        obs: dict[str, torch.Tensor],
        target_actions: dict[str, torch.Tensor],
        card_step_masks: torch.Tensor,
    ) -> tuple[torch.Tensor, dict[str, float]]:
        total_lp, _, _, details = self.evaluate_actions(
            obs, target_actions, card_step_masks, with_acc=True
        )
        nll = (-total_lp).mean()
        metrics = {
            "bc_loss": float(nll.item()),
            "op_acc": float(details["op_acc"].item()),
            "slot_acc": float(details["slot_acc"].item()),
            "card_acc": float(details["card_acc"].item()),
        }
        return nll, metrics
