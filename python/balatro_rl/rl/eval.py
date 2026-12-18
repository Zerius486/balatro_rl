"""Fixed-seed unbiased evaluator for heuristic and neural policies."""

from __future__ import annotations

from typing import Any

import numpy as np
import torch

from balatro_rl.rl.exit_search import search_macro_actions
from balatro_rl.rl.model import BalatroActorCritic
from balatro_rl.rl.vec_env import ACTION_OPS, BalatroVecEnv, obs_to_torch


@torch.no_grad()
def evaluate_policy(
    policy: BalatroActorCritic | str,
    *,
    num_episodes: int = 256,
    seed_offset: int = 100_000,
    stake: str = "white",
    deck: str = "red",
    max_steps: int = 512,
    reward_mode: str = "v1",
    deterministic: bool = True,
    device: torch.device | str = "cpu",
    use_bf16: bool = False,
    hybrid_solver_mode: str | None = None,
    search_macro: bool = False,
    search_macro_worlds: int = 4,
    search_macro_horizon: int = 36,
) -> dict[str, Any]:
    """Evaluate policy once per fixed seed `[seed_offset, seed_offset + num_episodes)`."""
    vec = BalatroVecEnv(
        lookahead=False if isinstance(policy, str) else policy.cfg.lookahead_enabled,
        num_envs=num_episodes,
        seed=0,
        stake=stake,
        deck=deck,
        max_steps=max_steps,
        reward_mode=reward_mode,
        failure_restart_prob=0.0,
    )
    seeds = [seed_offset + i for i in range(num_episodes)]
    obs = vec.reset(seeds=seeds)

    is_builtin = isinstance(policy, str)
    if not is_builtin:
        assert isinstance(policy, BalatroActorCritic)
        was_training = policy.training
        policy.eval()
        dev = torch.device(device)
    else:
        was_training = False
        dev = torch.device("cpu")

    collected = np.zeros(num_episodes, dtype=bool)
    ep_won = np.zeros(num_episodes, dtype=bool)
    ep_ante = np.zeros(num_episodes, dtype=np.int32)
    ep_blinds = np.zeros(num_episodes, dtype=np.int32)
    ep_ret = np.zeros(num_episodes, dtype=np.float32)
    ep_len = np.zeros(num_episodes, dtype=np.int32)
    op_counts = np.zeros(len(ACTION_OPS), dtype=np.int64)

    amp_enabled = use_bf16 and dev.type == "cuda"
    step_guard = 0
    max_eval_iters = max_steps + 16

    while not bool(collected.all()) and step_guard < max_eval_iters:
        step_guard += 1
        if is_builtin:
            if policy == "solver_fast":
                act_np = vec.solver_actions(mode="fast")
            elif policy == "solver_deep":
                act_np = vec.solver_actions(mode="deep")
            else:
                act_np = vec.heuristic_actions()
        else:
            assert isinstance(policy, BalatroActorCritic)
            obs_t = obs_to_torch(obs, dev)
            with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=amp_enabled):
                act_t, _, _, _, _ = policy.act(obs_t, deterministic=deterministic)
            act_np = {k: v.detach().cpu().numpy().astype(np.int32) for k, v in act_t.items()}
            if search_macro:
                act_np = search_macro_actions(
                    vec,
                    obs,
                    act_np,
                    ~collected,
                    policy,
                    dev,
                    amp_enabled,
                    num_worlds=search_macro_worlds,
                    horizon=search_macro_horizon,
                    seed=seed_offset + step_guard,
                )
            if hybrid_solver_mode is not None:
                is_playing = (obs["global_scalars"][:, 1] > 0.5) & (~collected)
                if is_playing.any():
                    solver_act = vec.solver_actions(mode=hybrid_solver_mode)
                    for k, v in solver_act.items():
                        act_np[k][is_playing] = v[is_playing]

        active_mask = ~collected
        if active_mask.any():
            ops = act_np["op_type"][active_mask]
            op_counts += np.bincount(ops, minlength=len(ACTION_OPS))

        obs, _, _, _, ep_info = vec.step(act_np)
        newly_done = ep_info["done"] & (~collected)
        if newly_done.any():
            collected[newly_done] = True
            ep_won[newly_done] = ep_info["won"][newly_done]
            ep_ante[newly_done] = ep_info["ante"][newly_done]
            ep_blinds[newly_done] = ep_info["blinds_won"][newly_done]
            ep_ret[newly_done] = ep_info["ep_return"][newly_done]
            ep_len[newly_done] = ep_info["ep_len"][newly_done]

    if not is_builtin and was_training:
        assert isinstance(policy, BalatroActorCritic)
        policy.train()

    antes = ep_ante[collected] if collected.any() else ep_ante
    total_ops = max(int(op_counts.sum()), 1)
    op_ratios = {f"ratio/{name}": float(op_counts[i] / total_ops) for i, name in enumerate(ACTION_OPS)}

    metrics: dict[str, Any] = {
        "episodes_completed": int(collected.sum()),
        "win_rate": float(ep_won[collected].mean()) if collected.any() else 0.0,
        "mean_ante": float(antes.mean()),
        "p90_ante": float(np.percentile(antes, 90)),
        "max_ante": int(antes.max()),
        "mean_blinds_won": float(ep_blinds[collected].mean()) if collected.any() else 0.0,
        "avg_return": float(ep_ret[collected].mean()) if collected.any() else 0.0,
        "avg_len": float(ep_len[collected].mean()) if collected.any() else 0.0,
        "op_ratios": op_ratios,
    }
    return metrics
