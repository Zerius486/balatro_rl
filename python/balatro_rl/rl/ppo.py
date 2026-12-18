"""Masked PPO with GAE, per-head entropies, and optional decaying BC KL anchoring."""

from __future__ import annotations

import copy
import dataclasses
import json
import math
import os
import time
from collections import deque
from pathlib import Path
from typing import Any

import numpy as np
import torch
import torch.nn.functional as F

from balatro_rl.rl.eval import evaluate_policy
from balatro_rl.rl.exit_search import MacroExitBuffer, run_macro_exit_search
from balatro_rl.rl.model import BalatroActorCritic, distributional_value_loss
from balatro_rl.rl.vec_env import CARD_ACTION_VOCAB, BalatroVecEnv, obs_to_torch


def _atomic_torch_save(payload: Any, path: Path) -> None:
    tmp_path = path.with_suffix(".pt.tmp")
    torch.save(payload, tmp_path)
    os.replace(tmp_path, path)


def _alloc_rollout_buffers(
    vec: BalatroVecEnv, num_steps: int, device: torch.device
) -> tuple[dict[str, torch.Tensor], dict[str, torch.Tensor], torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
    n = vec.num_envs
    obs_buf: dict[str, torch.Tensor] = {}
    for name, (shape, dtype_name) in vec.schema["fields"].items():
        if dtype_name == "uint8":
            dt = torch.bool
        elif dtype_name == "int32":
            dt = torch.long
        else:
            dt = torch.float32
        obs_buf[name] = torch.empty((num_steps, *shape), dtype=dt, device=device)

    act_buf = {
        "op_type": torch.empty((num_steps, n), dtype=torch.long, device=device),
        "slot_primary": torch.empty((num_steps, n), dtype=torch.long, device=device),
        "slot_secondary": torch.empty((num_steps, n), dtype=torch.long, device=device),
        "cards": torch.empty((num_steps, n, 5), dtype=torch.long, device=device),
    }
    card_masks = torch.empty((num_steps, n, 5, CARD_ACTION_VOCAB), dtype=torch.bool, device=device)
    logprobs = torch.empty((num_steps, n), dtype=torch.float32, device=device)
    rewards = torch.empty((num_steps, n), dtype=torch.float32, device=device)
    dones = torch.empty((num_steps, n), dtype=torch.bool, device=device)
    values = torch.empty((num_steps, n), dtype=torch.float32, device=device)
    return obs_buf, act_buf, card_masks, logprobs, rewards, dones, values


def run_ppo_train(
    model: BalatroActorCritic,
    cfg: dict[str, Any],
    run_dir: Path,
    device: torch.device,
    *,
    bc_ref: BalatroActorCritic | None = None,
    resume: bool = False,
) -> dict[str, Any]:
    """Run vectorized Masked PPO training loop."""
    num_envs = int(cfg.get("num_envs", 256))
    num_steps = int(cfg.get("num_steps", 128))
    total_steps = int(cfg.get("total_ppo_steps", 50_000_000))
    batch_size = num_envs * num_steps
    num_updates = max(total_steps // batch_size, 1)

    ppo_epochs = int(cfg.get("ppo_epochs", 4))
    minibatch_size = int(cfg.get("minibatch_size", 2048))
    lr = float(cfg.get("lr", 2e-4))
    weight_decay = float(cfg.get("weight_decay", 1e-4))
    gamma = float(cfg.get("gamma", 0.995))
    gae_lambda = float(cfg.get("gae_lambda", 0.95))
    gae_lambda_combat = float(cfg.get("gae_lambda_combat", gae_lambda))
    gae_lambda_macro = float(cfg.get("gae_lambda_macro", gae_lambda))
    clip_eps = float(cfg.get("clip_eps", 0.2))
    vf_coef = float(cfg.get("vf_coef", 0.5))
    ent_op_w = float(cfg.get("ent_op", 0.015))
    ent_slot_w = float(cfg.get("ent_slot", 0.01))
    ent_card_w = float(cfg.get("ent_card", 0.01))
    ent_op_min = float(cfg.get("ent_op_min", ent_op_w))
    ent_slot_min = float(cfg.get("ent_slot_min", ent_slot_w))
    ent_card_min = float(cfg.get("ent_card_min", ent_card_w))
    ent_anneal_start = int(cfg.get("ent_anneal_start_update", 0))
    ent_anneal_end = int(cfg.get("ent_anneal_end_update", num_updates))
    max_grad_norm = float(cfg.get("max_grad_norm", 0.5))
    ret_scale = float(cfg.get("ret_scale", 10.0))
    critic_warmup_updates = int(cfg.get("critic_warmup_updates", 0))
    target_kl_raw = cfg.get("target_kl", None)
    target_kl = float(target_kl_raw) if target_kl_raw is not None else None
    bc_kl_coef = float(cfg.get("bc_kl_coef", 0.05))
    bc_kl_decay_updates = int(cfg.get("bc_kl_decay_updates", 300))
    macro_explore_eps = float(cfg.get("macro_explore_eps", 0.0))
    macro_explore_min_eps = float(cfg.get("macro_explore_min_eps", 0.0))
    aux_coef = float(cfg.get("aux_coef", 0.0))
    ema_decay = float(cfg.get("ema_decay", 0.0))
    reward_mode = str(cfg.get("reward_mode", "v1"))
    failure_restart_prob = float(cfg.get("failure_restart_prob", 0.0))
    shaping_start = int(cfg.get("shaping_anneal_start_update", 0))
    shaping_end = int(cfg.get("shaping_anneal_end_update", 0))
    shaping_min = float(cfg.get("shaping_min_scale", 0.15))
    shaping_min_eval_wr = float(cfg.get("shaping_min_eval_win_rate", 0.0))
    torch_compile = bool(cfg.get("torch_compile", False))
    torch_compile_mode = str(cfg.get("torch_compile_mode", "default"))
    exit_coef = float(cfg.get("exit_coef", 0.0))
    exit_vf_coef = float(cfg.get("exit_vf_coef", 0.0))
    exit_refresh_interval = max(int(cfg.get("exit_refresh_interval", 4)), 1)
    exit_num_roots = max(int(cfg.get("exit_num_roots", 24)), 1)
    exit_max_candidates = max(int(cfg.get("exit_max_candidates", 6)), 2)
    exit_num_worlds = max(int(cfg.get("exit_num_worlds", 4)), 1)
    exit_horizon = max(int(cfg.get("exit_horizon", 40)), 2)
    exit_buffer_size = max(int(cfg.get("exit_buffer_size", 2048)), 16)
    exit_min_samples = max(int(cfg.get("exit_min_samples", 64)), 1)
    exit_batch_size = max(int(cfg.get("exit_batch_size", 256)), 1)
    exit_min_advantage = float(cfg.get("exit_min_advantage", 0.015))
    eval_interval = int(cfg.get("eval_interval", 25))
    eval_episodes = int(cfg.get("eval_episodes", 256))
    log_interval = int(cfg.get("log_interval", 5))
    use_bf16 = bool(cfg.get("bf16", True)) and device.type == "cuda" and torch.cuda.is_bf16_supported()
    if device.type == "cuda":
        torch.set_float32_matmul_precision("high")
        torch.backends.cuda.matmul.allow_tf32 = True

    stake = str(cfg.get("stake", "white"))
    deck = str(cfg.get("deck", "red"))
    max_steps = int(cfg.get("max_steps", 512))
    seed = int(cfg.get("seed", 0))

    optimizer = torch.optim.AdamW(model.parameters(), lr=lr, weight_decay=weight_decay)

    def lr_lambda(update_idx: int) -> float:
        progress = update_idx / max(num_updates, 1)
        return 0.1 + 0.9 * 0.5 * (1.0 + math.cos(math.pi * progress))

    scheduler = torch.optim.lr_scheduler.LambdaLR(optimizer, lr_lambda)

    start_update = 1
    global_step = 0
    best_score = (-1.0, -1.0)
    shaping_unlocked = shaping_min_eval_wr <= 0.0
    shaping_unlock_update = shaping_start
    latest_path = run_dir / "latest.pt"
    best_path = run_dir / "best.pt"
    resume_ema_state: dict[str, Any] | None = None
    source_cfg = cfg
    recover_teacher = True

    if resume and latest_path.exists():
        ckpt = torch.load(latest_path, map_location=device, weights_only=False)
        model.cfg.check_observation_mode(ckpt)
        model.load_state_dict(ckpt["model"])
        optimizer.load_state_dict(ckpt["optimizer"])
        scheduler.load_state_dict(ckpt["scheduler"])
        start_update = int(ckpt["update"]) + 1
        global_step = int(ckpt["global_step"])
        best_score = tuple(ckpt.get("best_score", (-1.0, -1.0)))
        shaping_unlocked = bool(
            ckpt.get("shaping_unlocked", shaping_min_eval_wr <= 0.0)
        ) or (best_score[0] >= shaping_min_eval_wr)
        shaping_unlock_update = int(ckpt.get("shaping_unlock_update", shaping_start))
        resume_ema_state = ckpt.get("ema_model")
        source_cfg = ckpt.get("config", cfg)
        print(f"[PPO] Resumed from update {start_update - 1} (global_step={global_step:,})", flush=True)
        recover_teacher = "bc_ref" not in ckpt
        if bc_kl_coef > 0.0 and bc_ref is None and ckpt.get("bc_ref") is not None:
            bc_ref = copy.deepcopy(model).to(device)
            bc_ref.load_state_dict(ckpt["bc_ref"])
        del ckpt

    # Older latest.pt files only stored the learner. Recover the original teacher
    # from BC pretraining or from the same transfer checkpoint used by train.py.
    if (
        recover_teacher
        and bc_ref is None
        and bc_kl_coef > 0.0
        and start_update <= bc_kl_decay_updates
    ):
        bc_best_path = run_dir / "bc_best.pt"
        init_path = source_cfg.get("init_checkpoint")
        use_init = bool(init_path) and int(source_cfg.get("bc_updates", 400)) == 0
        source = Path(init_path) if use_init else bc_best_path
        if source.exists():
            teacher = torch.load(source, map_location=device, weights_only=False)
            use_ema = use_init and source_cfg.get("init_use_ema", True)
            key = "ema_model" if use_ema and teacher.get("ema_model") is not None else "model"
            bc_ref = copy.deepcopy(model).to(device)
            bc_ref.load_state_dict(teacher[key])
            del teacher
        elif start_update > 1 and (init_path or source_cfg.get("bc_updates", 400) > 0):
            raise FileNotFoundError(f"Cannot resume BC KL without the reference model: {source}")

    if bc_ref is not None:
        if bc_ref is model:
            bc_ref = copy.deepcopy(model).to(device)
        bc_ref.eval()
        for p in bc_ref.parameters():
            p.requires_grad_(False)

    ema_model: BalatroActorCritic | None = None
    if ema_decay > 0.0:
        ema_model = copy.deepcopy(model).to(device)
        if resume_ema_state is not None:
            ema_model.load_state_dict(resume_ema_state)
        ema_model.eval()
        for p in ema_model.parameters():
            p.requires_grad_(False)

    search_model: BalatroActorCritic | None = None
    sync_search_model = False
    exit_buffer: MacroExitBuffer | None = None
    exit_rng = np.random.default_rng(seed + 9001)
    if exit_coef > 0.0:
        exit_buffer = MacroExitBuffer(max_size=exit_buffer_size)
        if ema_model is not None:
            search_model = ema_model
        else:
            # Keep an uncompiled copy for variable-size ExIt search rollouts.
            search_model = copy.deepcopy(model).to(device)
            search_model.eval()
            for p in search_model.parameters():
                p.requires_grad_(False)
            sync_search_model = True

    if torch_compile and device.type == "cuda":
        ok = model.compile_encoder(mode=torch_compile_mode)
        print(f"[PPO] torch.compile(encoder, mode={torch_compile_mode!r}) enabled={ok}", flush=True)

    vec = BalatroVecEnv(
        lookahead=model.cfg.lookahead_enabled,
        num_envs=num_envs,
        seed=seed,
        stake=stake,
        deck=deck,
        max_steps=max_steps,
        reward_mode=reward_mode,
        failure_restart_prob=failure_restart_prob,
    )
    obs_np = vec.reset()
    obs_t = obs_to_torch(obs_np, device)

    obs_buf, act_buf, card_masks_buf, logp_buf, rew_buf, done_buf, val_buf = _alloc_rollout_buffers(
        vec, num_steps, device
    )
    ep_full_done_buf = torch.zeros((num_steps, num_envs), dtype=torch.bool, device=device)
    ep_win_buf = torch.zeros((num_steps, num_envs), dtype=torch.float32, device=device)
    ep_ante_buf = torch.zeros((num_steps, num_envs), dtype=torch.float32, device=device)
    ep_blinds_buf = torch.zeros((num_steps, num_envs), dtype=torch.float32, device=device)

    recent_antes: deque[int] = deque(maxlen=512)
    recent_wins: deque[bool] = deque(maxlen=512)
    recent_rets: deque[float] = deque(maxlen=512)
    recent_lens: deque[int] = deque(maxlen=512)

    metrics_path = run_dir / "metrics.jsonl"
    t_start = time.perf_counter()
    last_eval: dict[str, Any] = {}
    last_exit_stats: dict[str, float] = {
        "roots": 0.0,
        "improved_frac": 0.0,
        "mean_q_gain": 0.0,
        "mean_q_best": 0.0,
        "search_sec": 0.0,
    }

    for update in range(start_update, num_updates + 1):
        shaping_scale = 1.0
        if shaping_unlocked and shaping_end > shaping_start:
            eff_start = max(shaping_start, shaping_unlock_update)
            eff_span = max(shaping_end - shaping_start, 1)
            eff_end = eff_start + eff_span
            if update <= eff_start:
                shaping_scale = 1.0
            elif update >= eff_end:
                shaping_scale = shaping_min
            else:
                frac = (update - eff_start) / eff_span
                shaping_scale = 1.0 - frac * (1.0 - shaping_min)
        vec.set_shaping_scale(shaping_scale)
        progress = (update - 1) / max(num_updates - 1, 1)
        cur_macro_eps = macro_explore_eps + progress * (macro_explore_min_eps - macro_explore_eps)
        if ent_anneal_end > ent_anneal_start:
            ent_frac = min(
                max((update - ent_anneal_start) / (ent_anneal_end - ent_anneal_start), 0.0),
                1.0,
            )
        else:
            ent_frac = 0.0
        cur_ent_op = ent_op_w + ent_frac * (ent_op_min - ent_op_w)
        cur_ent_slot = ent_slot_w + ent_frac * (ent_slot_min - ent_slot_w)
        cur_ent_card = ent_card_w + ent_frac * (ent_card_min - ent_card_w)

        t_roll0 = time.perf_counter()
        ep_full_done_buf.zero_()
        model.eval()
        with torch.no_grad():
            for t in range(num_steps):
                for k in obs_buf:
                    obs_buf[k][t].copy_(obs_t[k])

                with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                    act_t, lp_t, _, val_t, c_masks_t = model.act(
                        obs_t, deterministic=False, macro_explore_eps=cur_macro_eps
                    )

                for k in act_buf:
                    act_buf[k][t].copy_(act_t[k])
                card_masks_buf[t].copy_(c_masks_t)
                logp_buf[t].copy_(lp_t)
                val_buf[t].copy_(val_t.float())

                act_np = {k: v.detach().cpu().numpy().astype(np.int32) for k, v in act_t.items()}
                obs_np, rew_np, term_np, trunc_np, ep_info = vec.step(act_np)

                rew_buf[t].copy_(torch.from_numpy(rew_np).to(device))
                done_np = term_np | trunc_np
                done_buf[t].copy_(torch.from_numpy(done_np).to(device))
                obs_t = obs_to_torch(obs_np, device)

                if ep_info["done"].any():
                    mask_full = ep_info["done"] & (~ep_info["is_restarted"])
                    if mask_full.any():
                        ep_full_done_buf[t].copy_(torch.from_numpy(mask_full).to(device))
                        ep_win_buf[t].copy_(
                            torch.from_numpy(ep_info["won"].astype(np.float32)).to(device)
                        )
                        ep_ante_buf[t].copy_(
                            torch.from_numpy((ep_info["ante"] / 8.0).astype(np.float32)).to(device)
                        )
                        ep_blinds_buf[t].copy_(
                            torch.from_numpy((ep_info["blinds_won"] / 24.0).astype(np.float32)).to(
                                device
                            )
                        )
                        recent_antes.extend(ep_info["ante"][mask_full].tolist())
                        recent_wins.extend(ep_info["won"][mask_full].tolist())
                        recent_rets.extend(ep_info["ep_return"][mask_full].tolist())
                        recent_lens.extend(ep_info["ep_len"][mask_full].tolist())

            global_step += batch_size

            with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                cls_next, _ = model.encode(obs_t)
                next_value, _ = model.predict_value(cls_next)
                next_value = next_value.float()

            advantages = torch.zeros_like(rew_buf)
            last_gae = torch.zeros((num_envs,), dtype=torch.float32, device=device)
            has_extra_ids = "extra_global_ids" in obs_buf
            for t in reversed(range(num_steps)):
                non_term = (~done_buf[t]).float()
                next_v = next_value if t == num_steps - 1 else val_buf[t + 1]
                delta = rew_buf[t] + gamma * next_v * non_term - val_buf[t]
                if has_extra_ids:
                    is_macro_t = obs_buf["extra_global_ids"][t, :, 3] > 0
                    lam_t = torch.where(is_macro_t, gae_lambda_macro, gae_lambda_combat)
                else:
                    lam_t = gae_lambda
                last_gae = delta + gamma * lam_t * non_term * last_gae
                advantages[t] = last_gae
            returns = advantages + val_buf

            aux_valid = torch.zeros((num_steps, num_envs), dtype=torch.bool, device=device)
            aux_targets = torch.zeros((num_steps, num_envs, 3), dtype=torch.float32, device=device)
            if aux_coef > 0.0 and model.aux_head is not None:
                cur_valid = torch.zeros((num_envs,), dtype=torch.bool, device=device)
                cur_target = torch.zeros((num_envs, 3), dtype=torch.float32, device=device)
                for t in reversed(range(num_steps)):
                    d_t = done_buf[t]
                    if d_t.any():
                        cur_valid = torch.where(d_t, False, cur_valid)
                    fd_t = ep_full_done_buf[t]
                    if fd_t.any():
                        new_tgt = torch.stack(
                            [ep_win_buf[t], ep_ante_buf[t], ep_blinds_buf[t]], dim=-1
                        )
                        cur_valid = torch.where(fd_t, True, cur_valid)
                        cur_target = torch.where(fd_t.unsqueeze(-1), new_tgt, cur_target)
                    aux_valid[t] = cur_valid
                    aux_targets[t] = cur_target

        t_roll = time.perf_counter() - t_roll0

        flat_obs = {k: v.reshape(-1, *v.shape[2:]) for k, v in obs_buf.items()}
        flat_act = {k: v.reshape(-1, *v.shape[2:]) for k, v in act_buf.items()}
        flat_masks = card_masks_buf.reshape(-1, 5, CARD_ACTION_VOCAB)
        flat_logp = logp_buf.reshape(-1)
        flat_adv = advantages.reshape(-1)
        flat_ret = returns.reshape(-1)
        flat_val = val_buf.reshape(-1)
        flat_aux_valid = aux_valid.reshape(-1)
        flat_aux_tgt = aux_targets.reshape(-1, 3)

        is_critic_warmup = update <= critic_warmup_updates
        if (
            not is_critic_warmup
            and exit_coef > 0.0
            and exit_buffer is not None
            and search_model is not None
            and (update - critic_warmup_updates - 1) % exit_refresh_interval == 0
        ):
            if sync_search_model:
                with torch.no_grad():
                    for p_s, p in zip(search_model.parameters(), model.parameters(), strict=True):
                        p_s.data.copy_(p.data)
            last_exit_stats = run_macro_exit_search(
                vec,
                obs_np,
                search_model,
                exit_buffer,
                device,
                use_bf16,
                gamma=gamma,
                num_roots=exit_num_roots,
                max_candidates=exit_max_candidates,
                num_worlds=exit_num_worlds,
                horizon=exit_horizon,
                min_advantage=exit_min_advantage,
                seed=seed * 100_003 + update,
            )

        kl_w = 0.0
        if (
            not is_critic_warmup
            and bc_ref is not None
            and bc_kl_coef > 0.0
            and update <= bc_kl_decay_updates
        ):
            kl_w = bc_kl_coef * (1.0 - (update - 1) / max(bc_kl_decay_updates, 1))

        t_opt0 = time.perf_counter()
        model.train()
        stat_pg = 0.0
        stat_vf = 0.0
        stat_aux = 0.0
        stat_ent_op = 0.0
        stat_ent_slot = 0.0
        stat_ent_card = 0.0
        stat_kl = 0.0
        stat_bc_kl = 0.0
        stat_exit_pi = 0.0
        stat_exit_vf = 0.0
        stat_batches = 0

        for _epoch in range(ppo_epochs):
            perm = torch.randperm(batch_size, device=device)
            epoch_kl_sum = 0.0
            epoch_batches = 0
            for start in range(0, batch_size, minibatch_size):
                idx = perm[start : start + minibatch_size]
                mb_obs = {k: v[idx] for k, v in flat_obs.items()}
                mb_act = {k: v[idx] for k, v in flat_act.items()}
                mb_masks = flat_masks[idx]
                mb_old_lp = flat_logp[idx]
                mb_adv = flat_adv[idx]
                mb_ret = flat_ret[idx]
                mb_old_val = flat_val[idx]
                mb_aux_valid = flat_aux_valid[idx]
                mb_aux_tgt = flat_aux_tgt[idx]

                mb_adv = (mb_adv - mb_adv.mean()) / (mb_adv.std() + 1e-8)

                optimizer.zero_grad(set_to_none=True)

                if is_critic_warmup:
                    with (
                        torch.no_grad(),
                        torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16),
                    ):
                        cls_out, _ = model.encode(mb_obs)
                    new_val_f, new_val_raw = model.predict_value(cls_out.float())
                    pg_loss = torch.zeros((), dtype=torch.float32, device=device)
                    if model.cfg.num_value_bins > 1:
                        v_loss = distributional_value_loss(
                            new_val_raw, mb_ret, model.value_bin_centers
                        )
                    else:
                        v_loss = 0.5 * ((new_val_f - mb_ret) / ret_scale).pow(2).mean()
                    loss = vf_coef * v_loss
                    aux_loss_val = 0.0
                    bc_kl_val = 0.0
                    approx_kl = 0.0
                    ent_op_val = 0.0
                    ent_slot_val = 0.0
                    ent_card_val = 0.0
                    ex_pi_val = 0.0
                    ex_vf_val = 0.0
                else:
                    with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                        new_lp, ent, new_val, details = model.evaluate_actions(
                            mb_obs, mb_act, mb_masks, macro_explore_eps=cur_macro_eps
                        )

                    new_val_f = new_val.float()
                    logratio = (new_lp - mb_old_lp).clamp(-15.0, 15.0)
                    ratio = logratio.exp()

                    pg_loss1 = -mb_adv * ratio
                    pg_loss2 = -mb_adv * torch.clamp(ratio, 1.0 - clip_eps, 1.0 + clip_eps)
                    pg_loss = torch.max(pg_loss1, pg_loss2).mean()

                    if model.cfg.num_value_bins > 1:
                        v_loss = distributional_value_loss(
                            details["value_logits"], mb_ret, model.value_bin_centers
                        )
                    else:
                        v_clipped = mb_old_val + torch.clamp(
                            new_val_f - mb_old_val,
                            -clip_eps * ret_scale,
                            clip_eps * ret_scale,
                        )
                        v_loss_unclipped = ((new_val_f - mb_ret) / ret_scale).pow(2)
                        v_loss_clipped = ((v_clipped - mb_ret) / ret_scale).pow(2)
                        v_loss = 0.5 * torch.max(v_loss_unclipped, v_loss_clipped).mean()

                    ent_bonus = (
                        cur_ent_op * ent["op"].mean()
                        + cur_ent_slot * ent["slot"].mean()
                        + cur_ent_card * ent["card"].mean()
                    )
                    loss = pg_loss + vf_coef * v_loss - ent_bonus

                    aux_loss_val = 0.0
                    if aux_coef > 0.0 and "aux_pred" in details and mb_aux_valid.any():
                        pred_a = details["aux_pred"][mb_aux_valid].float()
                        tgt_a = mb_aux_tgt[mb_aux_valid]
                        aux_loss = (
                            F.binary_cross_entropy_with_logits(pred_a[:, 0], tgt_a[:, 0])
                            + F.mse_loss(pred_a[:, 1], tgt_a[:, 1])
                            + F.mse_loss(pred_a[:, 2], tgt_a[:, 2])
                        )
                        loss = loss + aux_coef * aux_loss
                        aux_loss_val = float(aux_loss.item())

                    bc_kl_val = 0.0
                    if kl_w > 0.0 and bc_ref is not None:
                        with (
                            torch.no_grad(),
                            torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16),
                        ):
                            ref_lp, _, _, _ = bc_ref.evaluate_actions(
                                mb_obs, mb_act, mb_masks, macro_explore_eps=cur_macro_eps
                            )
                        delta_ref = (ref_lp - new_lp).clamp(-10.0, 10.0)
                        bc_kl = (delta_ref.exp() - 1.0 - delta_ref).mean()
                        loss = loss + kl_w * bc_kl
                        bc_kl_val = float(bc_kl.item())

                    ex_pi_val = 0.0
                    ex_vf_val = 0.0
                    if (
                        exit_coef > 0.0
                        and exit_buffer is not None
                        and len(exit_buffer) >= exit_min_samples
                    ):
                        ex_obs, ex_act, ex_masks, ex_q_tgt, ex_weight = exit_buffer.sample(
                            exit_batch_size, device, rng=exit_rng
                        )
                        with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                            ex_lp, _, ex_val, ex_details = model.evaluate_actions(
                                ex_obs, ex_act, ex_masks
                            )
                        w_sum = ex_weight.sum().clamp_min(1.0)
                        ex_pi_loss = (ex_weight * (-ex_lp.float()).clamp_max(12.0)).sum() / w_sum
                        if model.cfg.num_value_bins > 1:
                            ex_vf_loss = distributional_value_loss(
                                ex_details["value_logits"], ex_q_tgt, model.value_bin_centers
                            )
                        else:
                            ex_vf_loss = (
                                0.5 * ((ex_val.float() - ex_q_tgt) / ret_scale).pow(2).mean()
                            )
                        loss = loss + exit_coef * ex_pi_loss + exit_vf_coef * ex_vf_loss
                        ex_pi_val = float(ex_pi_loss.item())
                        ex_vf_val = float(ex_vf_loss.item())

                    with torch.no_grad():
                        approx_kl = float(((ratio - 1.0) - logratio).mean().item())
                        ent_op_val = float(ent["op"].mean().item())
                        ent_slot_val = float(ent["slot"].mean().item())
                        ent_card_val = float(ent["card"].mean().item())

                loss.backward()
                torch.nn.utils.clip_grad_norm_(model.parameters(), max_grad_norm)
                optimizer.step()

                stat_pg += float(pg_loss.item())
                stat_vf += float(v_loss.item())
                stat_aux += aux_loss_val
                stat_ent_op += ent_op_val
                stat_ent_slot += ent_slot_val
                stat_ent_card += ent_card_val
                stat_kl += approx_kl
                stat_bc_kl += bc_kl_val
                stat_exit_pi += ex_pi_val
                stat_exit_vf += ex_vf_val
                stat_batches += 1
                epoch_kl_sum += approx_kl
                epoch_batches += 1

            if (
                not is_critic_warmup
                and target_kl is not None
                and (epoch_kl_sum / max(epoch_batches, 1)) > target_kl
            ):
                break

        scheduler.step()
        if ema_model is not None:
            with torch.no_grad():
                for p_ema, p in zip(ema_model.parameters(), model.parameters(), strict=True):
                    p_ema.data.lerp_(p.data, 1.0 - ema_decay)
                for b_ema, b in zip(ema_model.buffers(), model.buffers(), strict=True):
                    b_ema.data.copy_(b.data)
        t_opt = time.perf_counter() - t_opt0

        inv_b = 1.0 / max(stat_batches, 1)
        if update == 1 or update % log_interval == 0 or update == num_updates:
            env_sps = batch_size / max(t_roll, 1e-6)
            total_sps = batch_size / max(t_roll + t_opt, 1e-6)
            mean_ante = float(np.mean(recent_antes)) if recent_antes else 0.0
            win_rate = float(np.mean(recent_wins)) if recent_wins else 0.0
            mean_ret = float(np.mean(recent_rets)) if recent_rets else 0.0
            rec = {
                "phase": "ppo",
                "update": update,
                "global_step": global_step,
                "lr": scheduler.get_last_lr()[0],
                "env_sps": round(env_sps, 1),
                "total_sps": round(total_sps, 1),
                "pg_loss": round(stat_pg * inv_b, 5),
                "vf_loss": round(stat_vf * inv_b, 5),
                "aux_loss": round(stat_aux * inv_b, 5),
                "ent_op": round(stat_ent_op * inv_b, 4),
                "ent_slot": round(stat_ent_slot * inv_b, 4),
                "ent_card": round(stat_ent_card * inv_b, 4),
                "approx_kl": round(stat_kl * inv_b, 5),
                "bc_kl": round(stat_bc_kl * inv_b, 5),
                "exit_pi_loss": round(stat_exit_pi * inv_b, 5),
                "exit_vf_loss": round(stat_exit_vf * inv_b, 5),
                "exit_imp_rate": round(last_exit_stats["improved_frac"], 4),
                "exit_q_gain": round(last_exit_stats["mean_q_gain"], 5),
                "exit_search_s": round(last_exit_stats["search_sec"], 3),
                "exit_buf": len(exit_buffer) if exit_buffer is not None else 0,
                "macro_eps": round(cur_macro_eps, 5),
                "rollout_win_rate": round(win_rate, 4),
                "rollout_mean_ante": round(mean_ante, 3),
                "rollout_mean_ret": round(mean_ret, 3),
                "critic_warmup": is_critic_warmup,
                "shaping_scale": round(shaping_scale, 3),
                "elapsed_s": round(time.perf_counter() - t_start, 1),
            }
            with metrics_path.open("a", encoding="utf-8") as f:
                f.write(json.dumps(rec) + "\n")
            exit_msg = ""
            if exit_coef > 0.0 and exit_buffer is not None:
                exit_msg = (
                    f" exit=({stat_exit_pi*inv_b:.3f}/{stat_exit_vf*inv_b:.3f}"
                    f" imp={last_exit_stats['improved_frac']*100:.0f}%"
                    f" dQ={last_exit_stats['mean_q_gain']:.3f}"
                    f" buf={len(exit_buffer)})"
                )
            print(
                f"[PPO {update:4d}/{num_updates} step={global_step:,}] "
                f"ante={mean_ante:.2f} win={win_rate*100:.1f}% ret={mean_ret:.2f} "
                f"pg={stat_pg*inv_b:.4f} vf={stat_vf*inv_b:.4f} aux={stat_aux*inv_b:.4f} "
                f"ent=({stat_ent_op*inv_b:.2f}/{stat_ent_slot*inv_b:.2f}/{stat_ent_card*inv_b:.2f}) "
                f"kl={stat_kl*inv_b:.4f} sps={total_sps:,.0f}{exit_msg}",
                flush=True,
            )

        if (eval_interval > 0 and update % eval_interval == 0) or update == num_updates:
            eval_net = ema_model if ema_model is not None else model
            ev = evaluate_policy(
                eval_net,
                num_episodes=eval_episodes,
                seed_offset=int(cfg.get("eval_seed_offset", 100_000)),
                stake=stake,
                deck=deck,
                max_steps=max_steps,
                reward_mode=reward_mode,
                deterministic=True,
                device=device,
                use_bf16=use_bf16,
            )
            last_eval = ev
            eval_rec = {
                "phase": "ppo_eval",
                "update": update,
                "global_step": global_step,
                "win_rate": ev["win_rate"],
                "mean_ante": ev["mean_ante"],
                "p90_ante": ev["p90_ante"],
                "mean_blinds_won": ev["mean_blinds_won"],
                "avg_return": ev["avg_return"],
                **ev["op_ratios"],
            }
            with metrics_path.open("a", encoding="utf-8") as f:
                f.write(json.dumps(eval_rec) + "\n")
            print(
                f"[PPO EVAL @ {global_step:,}] win_rate={ev['win_rate']*100:.2f}% "
                f"mean_ante={ev['mean_ante']:.2f} p90_ante={ev['p90_ante']:.1f} "
                f"blinds={ev['mean_blinds_won']:.2f} ret={ev['avg_return']:.2f}",
                flush=True,
            )
            if not shaping_unlocked and ev["win_rate"] >= shaping_min_eval_wr:
                shaping_unlocked = True
                shaping_unlock_update = update
                print(
                    f"[PPO] Shaping anneal unlocked @ update {update} "
                    f"(win_rate={ev['win_rate']*100:.2f}% >= {shaping_min_eval_wr*100:.1f}%)",
                    flush=True,
                )
            model_cfg_dict = dataclasses.asdict(model.cfg)
            score = (ev["win_rate"], ev["mean_ante"])
            if score > best_score:
                best_score = score
                best_ckpt: dict[str, Any] = {
                    "model": model.state_dict(),
                    "model_cfg": model_cfg_dict,
                    "eval": ev,
                    "global_step": global_step,
                }
                if ema_model is not None:
                    best_ckpt["ema_model"] = ema_model.state_dict()
                _atomic_torch_save(best_ckpt, best_path)

            latest_ckpt: dict[str, Any] = {
                "model": model.state_dict(),
                "model_cfg": model_cfg_dict,
                "optimizer": optimizer.state_dict(),
                "scheduler": scheduler.state_dict(),
                "update": update,
                "global_step": global_step,
                "best_score": best_score,
                "shaping_unlocked": shaping_unlocked,
                "shaping_unlock_update": shaping_unlock_update,
                "config": cfg,
            }
            if ema_model is not None:
                latest_ckpt["ema_model"] = ema_model.state_dict()
            if bc_kl_coef > 0.0 and update < bc_kl_decay_updates:
                # Explicit None distinguishes teacher-free training from legacy checkpoints.
                latest_ckpt["bc_ref"] = bc_ref.state_dict() if bc_ref is not None else None
            _atomic_torch_save(latest_ckpt, latest_path)

    return last_eval
