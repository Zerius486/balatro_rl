"""Streaming Behavioral Cloning warm-start from the fast Rust heuristic teacher."""

from __future__ import annotations

import json
import math
import time
from pathlib import Path
from typing import Any

import numpy as np
import torch

from balatro_rl.rl.eval import evaluate_policy
from balatro_rl.rl.model import BalatroActorCritic, compute_card_step_masks
from balatro_rl.rl.vec_env import BalatroVecEnv, obs_to_torch


def run_bc_pretrain(
    model: BalatroActorCritic,
    cfg: dict[str, Any],
    run_dir: Path,
    device: torch.device,
) -> dict[str, Any]:
    """Stream heuristic transitions on CPU VecEnv and update policy with masked BC."""
    bc_updates = int(cfg.get("bc_updates", 400))
    if bc_updates <= 0:
        return {}

    rollout_steps = int(cfg.get("bc_rollout_steps", 32))
    bc_epochs = int(cfg.get("bc_epochs", 2))
    minibatch = int(cfg.get("bc_minibatch", 2048))
    bc_lr = float(cfg.get("bc_lr", 5e-4))
    weight_decay = float(cfg.get("weight_decay", 1e-4))
    eval_interval = int(cfg.get("bc_eval_interval", 100))
    eval_episodes = int(cfg.get("eval_episodes", 256))
    use_bf16 = bool(cfg.get("bf16", True)) and device.type == "cuda" and torch.cuda.is_bf16_supported()

    num_envs = int(cfg.get("num_envs", 256))
    stake = str(cfg.get("stake", "white"))
    deck = str(cfg.get("deck", "red"))
    max_steps = int(cfg.get("max_steps", 512))
    seed = int(cfg.get("seed", 0))

    vec = BalatroVecEnv(
        lookahead=model.cfg.lookahead_enabled,
        num_envs=num_envs,
        seed=seed + 50_000,
        stake=stake,
        deck=deck,
        max_steps=max_steps,
    )
    obs_np = vec.reset()

    optimizer = torch.optim.AdamW(model.parameters(), lr=bc_lr, weight_decay=weight_decay)

    def lr_lambda(step_idx: int) -> float:
        progress = step_idx / max(bc_updates, 1)
        return 0.1 + 0.9 * 0.5 * (1.0 + math.cos(math.pi * progress))

    scheduler = torch.optim.lr_scheduler.LambdaLR(optimizer, lr_lambda)

    metrics_path = run_dir / "metrics.jsonl"
    best_score = (-1.0, -1.0)
    last_eval: dict[str, Any] = {}
    t_start = time.perf_counter()
    total_samples = 0

    model.train()
    for update in range(1, bc_updates + 1):
        obs_chunks: list[dict[str, torch.Tensor]] = []
        act_chunks: list[dict[str, torch.Tensor]] = []
        mask_chunks: list[torch.Tensor] = []

        t_collect0 = time.perf_counter()
        for _ in range(rollout_steps):
            h_act_np = vec.heuristic_actions()
            obs_t = obs_to_torch(obs_np, torch.device("cpu"))
            act_t = {
                k: torch.from_numpy(np.array(v, copy=True)).to(dtype=torch.long)
                for k, v in h_act_np.items()
            }
            c_masks = compute_card_step_masks(
                obs_t, act_t["op_type"], act_t["slot_primary"], act_t["cards"]
            )
            obs_chunks.append(obs_t)
            act_chunks.append(act_t)
            mask_chunks.append(c_masks)

            obs_np, _, _, _, _ = vec.step(h_act_np)
        t_collect = time.perf_counter() - t_collect0

        batch_obs = {
            k: torch.cat([c[k] for c in obs_chunks], dim=0).to(device, non_blocking=True)
            for k in obs_chunks[0]
        }
        batch_act = {
            k: torch.cat([c[k] for c in act_chunks], dim=0).to(device, non_blocking=True)
            for k in act_chunks[0]
        }
        batch_masks = torch.cat(mask_chunks, dim=0).to(device, non_blocking=True)

        n_samples = batch_masks.shape[0]
        total_samples += n_samples

        t_opt0 = time.perf_counter()
        agg = {"bc_loss": 0.0, "op_acc": 0.0, "slot_acc": 0.0, "card_acc": 0.0}
        n_batches = 0
        for _ in range(bc_epochs):
            perm = torch.randperm(n_samples, device=device)
            for start in range(0, n_samples, minibatch):
                idx = perm[start : start + minibatch]
                mb_obs = {k: v[idx] for k, v in batch_obs.items()}
                mb_act = {k: v[idx] for k, v in batch_act.items()}
                mb_mask = batch_masks[idx]

                optimizer.zero_grad(set_to_none=True)
                with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                    loss, m = model.bc_loss(mb_obs, mb_act, mb_mask)
                loss.backward()
                torch.nn.utils.clip_grad_norm_(model.parameters(), 0.5)
                optimizer.step()

                for k, val in m.items():
                    agg[k] += val
                n_batches += 1
        scheduler.step()
        t_opt = time.perf_counter() - t_opt0

        for k in agg:
            agg[k] /= max(n_batches, 1)

        if update == 1 or update % 20 == 0 or update == bc_updates:
            elapsed = time.perf_counter() - t_start
            sps = n_samples / max(t_collect + t_opt, 1e-6)
            record = {
                "phase": "bc",
                "update": update,
                "samples": total_samples,
                "lr": scheduler.get_last_lr()[0],
                "sps": round(sps, 1),
                "elapsed_s": round(elapsed, 1),
                **{k: round(v, 5) for k, v in agg.items()},
            }
            with metrics_path.open("a", encoding="utf-8") as f:
                f.write(json.dumps(record) + "\n")
            print(
                f"[BC {update:4d}/{bc_updates}] "
                f"loss={agg['bc_loss']:.4f} "
                f"op={agg['op_acc']*100:.1f}% "
                f"slot={agg['slot_acc']*100:.1f}% "
                f"card={agg['card_acc']*100:.1f}% "
                f"sps={sps:,.0f}",
                flush=True,
            )

        if (eval_interval > 0 and update % eval_interval == 0) or update == bc_updates:
            ev = evaluate_policy(
                model,
                num_episodes=eval_episodes,
                seed_offset=int(cfg.get("eval_seed_offset", 100_000)),
                stake=stake,
                deck=deck,
                max_steps=max_steps,
                deterministic=True,
                device=device,
                use_bf16=use_bf16,
            )
            last_eval = ev
            eval_rec = {
                "phase": "bc_eval",
                "update": update,
                "samples": total_samples,
                "win_rate": ev["win_rate"],
                "mean_ante": ev["mean_ante"],
                "p90_ante": ev["p90_ante"],
                "mean_blinds_won": ev["mean_blinds_won"],
                "avg_return": ev["avg_return"],
            }
            with metrics_path.open("a", encoding="utf-8") as f:
                f.write(json.dumps(eval_rec) + "\n")
            print(
                f"[BC EVAL @ {update}] win_rate={ev['win_rate']*100:.2f}% "
                f"mean_ante={ev['mean_ante']:.2f} p90_ante={ev['p90_ante']:.1f} "
                f"blinds={ev['mean_blinds_won']:.2f} ret={ev['avg_return']:.2f}",
                flush=True,
            )
            score = (ev["win_rate"], ev["mean_ante"])
            if score > best_score:
                best_score = score
                torch.save({"model": model.state_dict(), "eval": ev}, run_dir / "bc_best.pt")

    torch.save({"model": model.state_dict(), "eval": last_eval}, run_dir / "bc_final.pt")
    return last_eval
