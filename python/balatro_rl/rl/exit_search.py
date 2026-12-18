"""Pure-AI Determinized Macro Search & Expert Iteration (ExIt) buffer and rollouts.

Operates strictly on sanitized observations / `SandboxTemplate::new_macro` worlds
with zero human heuristic rules: candidate evaluation uses neural value estimates
and neural rollout rollouts, and policy improvement comes solely from discovering
higher-Q legal macro actions under Common Random Numbers (CRN).
"""

from __future__ import annotations

import time
from typing import Any

import numpy as np
import torch
import torch.nn.functional as F

from balatro_rl.rl.model import BalatroActorCritic
from balatro_rl.rl.vec_env import (
    CARD_ACTION_VOCAB,
    CARD_STOP,
    OP_BUY_AND_USE_SHOP,
    OP_BUY_SHOP,
    OP_CASH_OUT,
    OP_PICK_PACK,
    OP_REROLL_BOSS,
    OP_REROLL_SHOP,
    OP_SELECT_BLIND,
    OP_SELL_CONSUMABLE,
    OP_SELL_JOKER,
    OP_SKIP_BLIND,
    OP_SKIP_PACK,
    OP_USE_CONSUMABLE,
    BalatroVecEnv,
    obs_to_torch,
)

_NO_SLOT_OPS = (
    OP_SELECT_BLIND,
    OP_SKIP_BLIND,
    OP_REROLL_BOSS,
    OP_REROLL_SHOP,
    OP_CASH_OUT,
    OP_SKIP_PACK,
)

_SLOT_MASK_KEY: dict[int, str] = {
    OP_BUY_SHOP: "shop_buy_mask",
    OP_BUY_AND_USE_SHOP: "shop_buy_use_mask",
    OP_SELL_JOKER: "joker_sell_mask",
    OP_SELL_CONSUMABLE: "cons_sell_mask",
    OP_PICK_PACK: "pack_pick_mask",
}


class MacroExitBuffer:
    """Fixed-capacity CPU ring buffer of ExIt-improved macro training targets."""

    def __init__(self, max_size: int = 2048) -> None:
        self.max_size = max(int(max_size), 1)
        self.cursor = 0
        self.count = 0
        self.obs: dict[str, torch.Tensor] | None = None
        self.act = {
            "op_type": torch.empty((self.max_size,), dtype=torch.long),
            "slot_primary": torch.empty((self.max_size,), dtype=torch.long),
            "slot_secondary": torch.empty((self.max_size,), dtype=torch.long),
            "cards": torch.empty((self.max_size, 5), dtype=torch.long),
        }
        self.card_masks = torch.empty(
            (self.max_size, 5, CARD_ACTION_VOCAB), dtype=torch.bool
        )
        self.q_targets = torch.empty((self.max_size,), dtype=torch.float32)
        self.weights = torch.empty((self.max_size,), dtype=torch.float32)

    def __len__(self) -> int:
        return self.count

    def _ensure_obs_allocated(self, obs_np: dict[str, np.ndarray]) -> None:
        if self.obs is not None:
            return
        self.obs = {}
        for key, arr in obs_np.items():
            if arr.dtype == np.uint8:
                dt = torch.bool
            elif arr.dtype == np.int32:
                dt = torch.long
            else:
                dt = torch.float32
            self.obs[key] = torch.empty((self.max_size, *arr.shape[1:]), dtype=dt)

    def add_samples(
        self,
        obs_np: dict[str, np.ndarray],
        indices: list[int],
        actions: list[dict[str, Any]],
        card_masks: list[np.ndarray],
        q_targets: list[float],
        weights: list[float],
    ) -> int:
        if not indices:
            return 0
        self._ensure_obs_allocated(obs_np)
        assert self.obs is not None
        idx_arr = np.asarray(indices, dtype=np.int64)
        n = len(indices)

        pos_list = [(self.cursor + i) % self.max_size for i in range(n)]
        pos_t = torch.as_tensor(pos_list, dtype=torch.long)

        for key, arr in obs_np.items():
            slice_np = arr[idx_arr]
            if arr.dtype == np.uint8:
                src = torch.from_numpy(np.array(slice_np, copy=True)).to(dtype=torch.bool)
            elif arr.dtype == np.int32:
                src = torch.from_numpy(np.array(slice_np, copy=True)).to(dtype=torch.long)
            else:
                src = torch.from_numpy(np.array(slice_np, copy=True)).to(dtype=torch.float32)
            self.obs[key][pos_t] = src

        self.act["op_type"][pos_t] = torch.tensor(
            [int(a["op_type"]) for a in actions], dtype=torch.long
        )
        self.act["slot_primary"][pos_t] = torch.tensor(
            [int(a["slot_primary"]) for a in actions], dtype=torch.long
        )
        self.act["slot_secondary"][pos_t] = torch.tensor(
            [int(a["slot_secondary"]) for a in actions], dtype=torch.long
        )
        self.act["cards"][pos_t] = torch.from_numpy(
            np.stack([np.asarray(a["cards"], dtype=np.int64) for a in actions], axis=0)
        )
        self.card_masks[pos_t] = torch.from_numpy(
            np.stack([np.asarray(m, dtype=bool) for m in card_masks], axis=0)
        )
        self.q_targets[pos_t] = torch.tensor(q_targets, dtype=torch.float32)
        self.weights[pos_t] = torch.tensor(weights, dtype=torch.float32)

        self.cursor = (self.cursor + n) % self.max_size
        self.count = min(self.max_size, self.count + n)
        return n

    def sample(
        self,
        batch_size: int,
        device: torch.device,
        rng: np.random.Generator | None = None,
    ) -> tuple[
        dict[str, torch.Tensor],
        dict[str, torch.Tensor],
        torch.Tensor,
        torch.Tensor,
        torch.Tensor,
    ]:
        if self.count == 0 or self.obs is None:
            raise RuntimeError("Cannot sample from an empty MacroExitBuffer")
        if rng is None:
            if self.count >= batch_size:
                idx = torch.randperm(self.count)[:batch_size]
            else:
                idx = torch.randint(0, self.count, (batch_size,))
        else:
            replace = self.count < batch_size
            idx_np = rng.choice(self.count, size=batch_size, replace=replace)
            idx = torch.from_numpy(idx_np.astype(np.int64))

        obs_b = {k: v[idx].to(device=device, non_blocking=True) for k, v in self.obs.items()}
        act_b = {k: v[idx].to(device=device, non_blocking=True) for k, v in self.act.items()}
        cm_b = self.card_masks[idx].to(device=device, non_blocking=True)
        q_b = self.q_targets[idx].to(device=device, non_blocking=True)
        w_b = self.weights[idx].to(device=device, non_blocking=True)
        return obs_b, act_b, cm_b, q_b, w_b


def _enumerate_legal_macro_pairs(obs_np: dict[str, np.ndarray], env_idx: int) -> list[tuple[int, int]]:
    """Enumerate all legal non-card-targeting macro (op_type, slot_primary) pairs."""
    op_mask = obs_np["op_mask"][env_idx]
    pairs: list[tuple[int, int]] = []
    for op in _NO_SLOT_OPS:
        if op_mask[op]:
            pairs.append((op, 0))
    for op, mask_key in _SLOT_MASK_KEY.items():
        if op_mask[op]:
            smask = obs_np[mask_key][env_idx]
            for slot in np.flatnonzero(smask):
                pairs.append((op, int(slot)))
    if op_mask[OP_USE_CONSUMABLE]:
        cmask = obs_np["cons_use_mask"][env_idx]
        bounds = obs_np["cons_target_bounds"][env_idx]
        for slot in np.flatnonzero(cmask):
            if int(bounds[slot, 1]) == 0:
                pairs.append((OP_USE_CONSUMABLE, int(slot)))
    return pairs


def _action_key(act: dict[str, Any]) -> tuple[int, int, int, tuple[int, ...]]:
    return (
        int(act["op_type"]),
        int(act["slot_primary"]),
        int(act["slot_secondary"]),
        tuple(int(c) for c in act["cards"]),
    )


def _make_macro_action(op: int, slot1: int) -> dict[str, Any]:
    return {
        "op_type": int(op),
        "slot_primary": int(slot1),
        "slot_secondary": 0,
        "cards": np.full((5,), CARD_STOP, dtype=np.int32),
    }


@torch.no_grad()
def enumerate_macro_candidates(
    obs_np: dict[str, np.ndarray],
    root_indices: list[int],
    model: BalatroActorCritic,
    device: torch.device,
    use_bf16: bool,
    max_candidates: int = 6,
    rng: np.random.Generator | None = None,
) -> list[list[tuple[dict[str, Any], np.ndarray]]]:
    """Build up to `max_candidates` distinct legal macro actions per root.

    Candidate 0 is always the exact deterministic greedy action from `model.act()`.
    Remaining candidates combine top neural priors with legal-op-diverse exploration.
    """
    if not root_indices:
        return []
    if rng is None:
        rng = np.random.default_rng(0)

    idx_arr = np.asarray(root_indices, dtype=np.int64)
    root_obs_np = {k: v[idx_arr] for k, v in obs_np.items()}
    root_obs_t = obs_to_torch(root_obs_np, device)

    was_training = model.training
    model.eval()
    try:
        with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
            greedy_act, _, _, _, greedy_cmasks = model.act(root_obs_t, deterministic=True)
            cls_out, entities = model.encode(root_obs_t)

        op_logits = model.op_head(cls_out).float()
        op_mask_t = root_obs_t["op_mask"].bool()
        op_probs = F.softmax(op_logits.masked_fill(~op_mask_t, -1.0e9), dim=-1).cpu().numpy()

        raw_pairs = [_enumerate_legal_macro_pairs(obs_np, r) for r in root_indices]
        distinct_ops = sorted({op for plist in raw_pairs for op, _ in plist})

        slot_probs_by_op: dict[int, np.ndarray] = {}
        r_count = len(root_indices)
        for op in distinct_ops:
            if op in _NO_SLOT_OPS:
                slot_probs_by_op[op] = np.ones((r_count, 1), dtype=np.float32)
            else:
                op_vec = torch.full((r_count,), op, dtype=torch.long, device=device)
                with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                    q_slot1 = model.slot1_query(
                        torch.cat([cls_out, model.op_emb(op_vec)], dim=-1)
                    )
                    s1_logits, s1_mask = model._slot1_logits_and_mask(
                        root_obs_t, q_slot1, entities, op_vec
                    )
                s1_has = s1_mask.any(dim=-1)
                safe_s1 = s1_mask.clone()
                if not s1_has.all():
                    safe_s1[~s1_has, 0] = True
                s1_p = F.softmax(s1_logits.float().masked_fill(~safe_s1, -1.0e9), dim=-1)
                slot_probs_by_op[op] = s1_p.cpu().numpy()
    finally:
        if was_training:
            model.train()

    greedy_op = greedy_act["op_type"].detach().cpu().numpy().astype(np.int32)
    greedy_s1 = greedy_act["slot_primary"].detach().cpu().numpy().astype(np.int32)
    greedy_s2 = greedy_act["slot_secondary"].detach().cpu().numpy().astype(np.int32)
    greedy_cards = greedy_act["cards"].detach().cpu().numpy().astype(np.int32)
    greedy_cm_np = greedy_cmasks.detach().cpu().numpy().astype(bool)

    zero_cmask = np.zeros((5, CARD_ACTION_VOCAB), dtype=bool)
    num_prior = max(max_candidates - 3, 1)

    all_cands: list[list[tuple[dict[str, Any], np.ndarray]]] = []
    for local_i in range(r_count):
        g_act = {
            "op_type": int(greedy_op[local_i]),
            "slot_primary": int(greedy_s1[local_i]),
            "slot_secondary": int(greedy_s2[local_i]),
            "cards": greedy_cards[local_i].copy(),
        }
        chosen: list[tuple[dict[str, Any], np.ndarray]] = [(g_act, greedy_cm_np[local_i].copy())]
        seen_keys = {_action_key(g_act)}
        seen_ops = {int(g_act["op_type"])}

        scored_rest: list[tuple[float, int, int]] = []
        for op, s1 in raw_pairs[local_i]:
            cand_a = _make_macro_action(op, s1)
            k = _action_key(cand_a)
            if k in seen_keys:
                continue
            sp_idx = 0 if op in _NO_SLOT_OPS else s1
            prior = float(op_probs[local_i, op]) * float(slot_probs_by_op[op][local_i, sp_idx])
            scored_rest.append((prior, op, s1))

        scored_rest.sort(key=lambda x: -x[0])

        # 1. Top neural-prior alternatives
        for _prior, op, s1 in scored_rest[:num_prior]:
            if len(chosen) >= max_candidates:
                break
            cand_a = _make_macro_action(op, s1)
            k = _action_key(cand_a)
            if k not in seen_keys:
                seen_keys.add(k)
                seen_ops.add(op)
                chosen.append((cand_a, zero_cmask))

        # 2. Legal-op-diverse exploration: prioritize distinct uncovered op_types first
        if len(chosen) < max_candidates:
            uncovered = [x for x in scored_rest[num_prior:] if x[1] not in seen_ops]
            best_per_op: dict[int, tuple[float, int, int]] = {}
            for item in uncovered:
                if item[1] not in best_per_op:
                    best_per_op[item[1]] = item
            uncovered_items = list(best_per_op.values())
            if uncovered_items:
                order = rng.permutation(len(uncovered_items))
                for oi in order:
                    if len(chosen) >= max_candidates:
                        break
                    _prior, op, s1 = uncovered_items[int(oi)]
                    cand_a = _make_macro_action(op, s1)
                    k = _action_key(cand_a)
                    if k not in seen_keys:
                        seen_keys.add(k)
                        seen_ops.add(op)
                        chosen.append((cand_a, zero_cmask))

        # 3. Fill any remaining slots uniformly from remaining distinct legal actions
        if len(chosen) < max_candidates:
            rem = [
                x
                for x in scored_rest
                if _action_key(_make_macro_action(x[1], x[2])) not in seen_keys
            ]
            if rem:
                order = rng.permutation(len(rem))
                for oi in order:
                    if len(chosen) >= max_candidates:
                        break
                    _prior, op, s1 = rem[int(oi)]
                    cand_a = _make_macro_action(op, s1)
                    k = _action_key(cand_a)
                    if k not in seen_keys:
                        seen_keys.add(k)
                        chosen.append((cand_a, zero_cmask))

        all_cands.append(chosen)
    return all_cands


@torch.no_grad()
def evaluate_macro_candidates(
    vec: BalatroVecEnv,
    root_indices: list[int],
    cands_per_root: list[list[tuple[dict[str, Any], np.ndarray]]],
    model: BalatroActorCritic,
    device: torch.device,
    use_bf16: bool,
    *,
    gamma: float = 0.997,
    horizon: int = 40,
    num_worlds: int = 4,
    base_seed: int = 0,
) -> list[list[float]]:
    """Evaluate macro candidates in parallel determinized CRN sandboxes."""
    if not root_indices:
        return []

    fork_roots: list[int] = []
    fork_seeds: list[int] = []
    step0_ops: list[int] = []
    step0_s1: list[int] = []
    step0_s2: list[int] = []
    step0_cards: list[np.ndarray] = []
    offsets: list[tuple[int, int, int]] = []  # (start_idx, n_cands, n_worlds)

    seed_rng = np.random.default_rng(base_seed)
    for local_i, root_env_idx in enumerate(root_indices):
        cands = cands_per_root[local_i]
        world_seeds = [int(seed_rng.integers(1, 2**62)) for _ in range(num_worlds)]
        start_idx = len(fork_roots)
        for act, _ in cands:
            for ws in world_seeds:
                fork_roots.append(root_env_idx)
                fork_seeds.append(ws)
                step0_ops.append(int(act["op_type"]))
                step0_s1.append(int(act["slot_primary"]))
                step0_s2.append(int(act["slot_secondary"]))
                step0_cards.append(np.asarray(act["cards"], dtype=np.int32))
        offsets.append((start_idx, len(cands), num_worlds))

    total_m = len(fork_roots)
    if total_m == 0:
        return [[] for _ in root_indices]

    search_vec = vec.fork_sanitized_batch(fork_roots, fork_seeds)
    step0_act = {
        "op_type": np.asarray(step0_ops, dtype=np.int32),
        "slot_primary": np.asarray(step0_s1, dtype=np.int32),
        "slot_secondary": np.asarray(step0_s2, dtype=np.int32),
        "cards": np.stack(step0_cards, axis=0),
    }

    was_training = model.training
    model.eval()
    try:
        returns = np.zeros((total_m,), dtype=np.float64)
        alive = np.ones((total_m,), dtype=bool)
        discount = 1.0

        s_obs_np, rew_np, term_np, trunc_np, _ = search_vec.step(step0_act)
        returns += discount * rew_np
        alive &= ~(term_np | trunc_np)
        discount *= gamma

        for _step in range(1, horizon):
            if not alive.any():
                break
            s_obs_t = obs_to_torch(s_obs_np, device)
            with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                act_t, _, _, _, _ = model.act(s_obs_t, deterministic=True)
            act_np = {k: v.detach().cpu().numpy().astype(np.int32) for k, v in act_t.items()}
            s_obs_np, rew_np, term_np, trunc_np, _ = search_vec.step(act_np)
            returns[alive] += discount * rew_np[alive]
            alive &= ~(term_np | trunc_np)
            discount *= gamma

        if alive.any():
            s_obs_t = obs_to_torch(s_obs_np, device)
            with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                cls_h, _ = model.encode(s_obs_t)
                v_h, _ = model.predict_value(cls_h)
            v_np = v_h.float().detach().cpu().numpy()
            returns[alive] += discount * v_np[alive]
    finally:
        if was_training:
            model.train()

    q_out: list[list[float]] = []
    for start_idx, k_cands, w in offsets:
        block = returns[start_idx : start_idx + k_cands * w].reshape(k_cands, w)
        q_out.append([float(x) for x in block.mean(axis=1)])
    return q_out


def run_macro_exit_search(
    vec: BalatroVecEnv,
    obs_np: dict[str, np.ndarray],
    model: BalatroActorCritic,
    exit_buffer: MacroExitBuffer,
    device: torch.device,
    use_bf16: bool,
    *,
    gamma: float = 0.997,
    num_roots: int = 24,
    max_candidates: int = 6,
    num_worlds: int = 4,
    horizon: int = 40,
    min_advantage: float = 0.015,
    seed: int = 0,
) -> dict[str, float]:
    """Select macro roots, run CRN determinized rollouts, and fill `exit_buffer`."""
    t0 = time.perf_counter()
    gs = obs_np["global_scalars"]
    # Macro decision phases: BlindSelect (0), Shop (3), PackOpen (4)
    is_macro = (gs[:, 0] > 0.5) | (gs[:, 3] > 0.5) | (gs[:, 4] > 0.5)
    candidate_roots = [
        int(i)
        for i in np.flatnonzero(is_macro)
        if len(_enumerate_legal_macro_pairs(obs_np, int(i))) >= 2
    ]
    if not candidate_roots:
        return {
            "roots": 0.0,
            "improved_frac": 0.0,
            "mean_q_gain": 0.0,
            "mean_q_best": 0.0,
            "search_sec": time.perf_counter() - t0,
        }

    rng = np.random.default_rng(seed)
    if len(candidate_roots) > num_roots:
        picked = rng.choice(len(candidate_roots), size=num_roots, replace=False)
        roots = [candidate_roots[int(p)] for p in picked]
    else:
        roots = candidate_roots

    cands_per_root = enumerate_macro_candidates(
        obs_np,
        roots,
        model,
        device,
        use_bf16,
        max_candidates=max_candidates,
        rng=rng,
    )
    filtered_roots: list[int] = []
    filtered_cands: list[list[tuple[dict[str, Any], np.ndarray]]] = []
    for r, clist in zip(roots, cands_per_root, strict=True):
        if len(clist) >= 2:
            filtered_roots.append(r)
            filtered_cands.append(clist)

    if not filtered_roots:
        return {
            "roots": 0.0,
            "improved_frac": 0.0,
            "mean_q_gain": 0.0,
            "mean_q_best": 0.0,
            "search_sec": time.perf_counter() - t0,
        }

    q_matrix = evaluate_macro_candidates(
        vec,
        filtered_roots,
        filtered_cands,
        model,
        device,
        use_bf16,
        gamma=gamma,
        horizon=horizon,
        num_worlds=num_worlds,
        base_seed=seed + 101,
    )

    add_indices: list[int] = []
    add_actions: list[dict[str, Any]] = []
    add_cmasks: list[np.ndarray] = []
    add_q: list[float] = []
    add_w: list[float] = []

    improved_count = 0
    q_gains: list[float] = []
    q_bests: list[float] = []

    for root_idx, clist, q_vals in zip(filtered_roots, filtered_cands, q_matrix, strict=True):
        q0 = q_vals[0]
        best_c = int(np.argmax(q_vals))
        q_best = q_vals[best_c]
        gain = q_best - q0
        q_bests.append(q_best)
        q_gains.append(max(gain, 0.0))
        if best_c != 0 and gain >= min_advantage:
            improved_count += 1
            act, cmask = clist[best_c]
            weight = float(min(3.0, max(1.0, 1.0 + gain / 0.15)))
            add_indices.append(root_idx)
            add_actions.append(act)
            add_cmasks.append(cmask)
            add_q.append(q_best)
            add_w.append(weight)
        elif best_c == 0:
            act, cmask = clist[0]
            add_indices.append(root_idx)
            add_actions.append(act)
            add_cmasks.append(cmask)
            add_q.append(q_best)
            add_w.append(0.25)

    exit_buffer.add_samples(obs_np, add_indices, add_actions, add_cmasks, add_q, add_w)
    n_roots = len(filtered_roots)
    return {
        "roots": float(n_roots),
        "improved_frac": float(improved_count / max(n_roots, 1)),
        "mean_q_gain": float(np.mean(q_gains)) if q_gains else 0.0,
        "mean_q_best": float(np.mean(q_bests)) if q_bests else 0.0,
        "search_sec": time.perf_counter() - t0,
    }


def search_macro_actions(
    vec: BalatroVecEnv,
    obs_np: dict[str, np.ndarray],
    act_np: dict[str, np.ndarray],
    active_mask: np.ndarray,
    model: BalatroActorCritic,
    device: torch.device,
    use_bf16: bool,
    *,
    gamma: float = 0.997,
    max_candidates: int = 6,
    num_worlds: int = 4,
    horizon: int = 36,
    min_advantage: float = 0.015,
    seed: int = 0,
) -> dict[str, np.ndarray]:
    """Optional eval-time macro search override on active BlindSelect/Shop/PackOpen states."""
    gs = obs_np["global_scalars"]
    is_macro = ((gs[:, 0] > 0.5) | (gs[:, 3] > 0.5) | (gs[:, 4] > 0.5)) & active_mask
    roots = [
        int(i)
        for i in np.flatnonzero(is_macro)
        if len(_enumerate_legal_macro_pairs(obs_np, int(i))) >= 2
    ]
    if not roots:
        return act_np

    rng = np.random.default_rng(seed)
    cands_per_root = enumerate_macro_candidates(
        obs_np,
        roots,
        model,
        device,
        use_bf16,
        max_candidates=max_candidates,
        rng=rng,
    )
    valid_roots = [r for r, c in zip(roots, cands_per_root, strict=True) if len(c) >= 2]
    valid_cands = [c for c in cands_per_root if len(c) >= 2]
    if not valid_roots:
        return act_np

    q_matrix = evaluate_macro_candidates(
        vec,
        valid_roots,
        valid_cands,
        model,
        device,
        use_bf16,
        gamma=gamma,
        horizon=horizon,
        num_worlds=num_worlds,
        base_seed=seed + 37,
    )
    out = {k: v.copy() for k, v in act_np.items()}
    for root_idx, clist, q_vals in zip(valid_roots, valid_cands, q_matrix, strict=True):
        best_c = int(np.argmax(q_vals))
        if best_c != 0 and (q_vals[best_c] - q_vals[0]) >= min_advantage:
            best_a, _ = clist[best_c]
            out["op_type"][root_idx] = int(best_a["op_type"])
            out["slot_primary"][root_idx] = int(best_a["slot_primary"])
            out["slot_secondary"][root_idx] = int(best_a["slot_secondary"])
            out["cards"][root_idx] = np.asarray(best_a["cards"], dtype=np.int32)
    return out
