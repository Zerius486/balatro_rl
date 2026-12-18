"""CLI entry point for heuristic evaluation, BC warm-start, and Masked PPO training."""

from __future__ import annotations

import argparse
import copy
import json
from pathlib import Path
from typing import Any

import numpy as np
import torch
import yaml

from balatro_rl.rl.bc import run_bc_pretrain
from balatro_rl.rl.eval import evaluate_policy
from balatro_rl.rl.model import BalatroActorCritic, ModelConfig
from balatro_rl.rl.ppo import run_ppo_train


def set_seed(seed: int) -> None:
    np.random.seed(seed)
    torch.manual_seed(seed)
    if torch.cuda.is_available():
        torch.cuda.manual_seed_all(seed)


def main() -> None:
    parser = argparse.ArgumentParser(description="Train Balatro RL agent (BC + Masked PPO)")
    parser.add_argument("--config", type=Path, required=True, help="YAML config path")
    parser.add_argument("--stage", choices=["local", "blue", "purple", "gold"])
    parser.add_argument("--resume", action="store_true", help="Resume PPO from latest.pt")
    parser.add_argument("--eval-only", action="store_true", help="Only evaluate heuristic and checkpoint")
    parser.add_argument("--checkpoint", type=Path, default=None, help="Optional checkpoint for --eval-only")
    parser.add_argument(
        "--hybrid-solver",
        choices=["fast", "deep"],
        default=None,
        help="Optional diagnostic Playing-phase solver override (only allowed with --eval-only)",
    )
    parser.add_argument(
        "--search-macro",
        action="store_true",
        help="Optional diagnostic macro search override (only allowed with --eval-only)",
    )
    parser.add_argument(
        "--no-ema",
        action="store_true",
        help="Evaluate raw model weights instead of EMA weights when available",
    )
    parser.add_argument(
        "--output-dir",
        type=Path,
        default=None,
        help="Override config output_dir (e.g., Google Drive runs directory on Colab)",
    )
    parser.add_argument(
        "--init-checkpoint",
        type=Path,
        default=None,
        help="Override config init_checkpoint path",
    )
    args = parser.parse_args()

    if args.hybrid_solver is not None and not args.eval_only:
        raise SystemExit("--hybrid-solver is diagnostic-only and requires --eval-only")
    if args.search_macro and not args.eval_only:
        raise SystemExit("--search-macro is diagnostic-only and requires --eval-only")

    settings = yaml.safe_load(args.config.read_text(encoding="utf-8"))
    # Flat files remain usable for archived experiments and custom runs.
    if "common" in settings:
        cfg: dict[str, Any] = dict(settings[args.stage or "local"])
    elif args.stage:
        parser.error("--stage requires a multi-stage configuration")
    else:
        cfg = dict(settings)
    if args.output_dir is not None:
        cfg["output_dir"] = str(args.output_dir)
    if args.init_checkpoint is not None:
        cfg["init_checkpoint"] = str(args.init_checkpoint)
    run_name = str(cfg.get("run_name", "white_red_v1"))
    run_dir = Path(cfg.get("output_dir", "runs")) / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    device_str = str(cfg.get("device", "auto"))
    if device_str == "auto":
        device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    else:
        if device_str.startswith("cuda") and not torch.cuda.is_available():
            raise RuntimeError(
                f"Config requested device={device_str!r}, but torch.cuda.is_available() is False"
            )
        device = torch.device(device_str)

    set_seed(int(cfg.get("seed", 0)))
    stake = str(cfg.get("stake", "white"))
    deck = str(cfg.get("deck", "red"))
    max_steps = int(cfg.get("max_steps", 512))
    reward_mode = str(cfg.get("reward_mode", "v1"))
    eval_episodes = int(cfg.get("eval_episodes", 256))
    eval_seed_offset = int(cfg.get("eval_seed_offset", 100_000))

    model_cfg = ModelConfig(
        d_model=int(cfg.get("d_model", 192)),
        num_layers=int(cfg.get("num_layers", 3)),
        num_heads=int(cfg.get("num_heads", 6)),
        use_v3_features=bool(cfg.get("use_v3_features", False)),
        use_lookahead=cfg.get("use_lookahead", True),
        num_value_bins=int(cfg.get("num_value_bins", 1)),
        use_aux_heads=bool(cfg.get("use_aux_heads", False)),
        value_vmin=float(cfg.get("value_vmin", -2.0)),
        value_vmax=float(cfg.get("value_vmax", 4.0)),
    )
    if not isinstance(model_cfg.use_lookahead, bool):
        raise TypeError("use_lookahead must be a YAML boolean")
    model = BalatroActorCritic(model_cfg).to(device)
    n_params = sum(p.numel() for p in model.parameters())
    print(
        f"[INIT] device={device} model_params={n_params:,} "
        f"stake={stake} deck={deck} reward_mode={reward_mode} lookahead={model_cfg.lookahead_enabled}",
        flush=True,
    )

    # 1. Always log fixed-seed heuristic baseline first
    h_eval = evaluate_policy(
        "heuristic",
        num_episodes=eval_episodes,
        seed_offset=eval_seed_offset,
        stake=stake,
        deck=deck,
        max_steps=max_steps,
        reward_mode=reward_mode,
    )
    print(
        f"[HEURISTIC BASELINE ({eval_episodes} seeds)] "
        f"win_rate={h_eval['win_rate']*100:.2f}% "
        f"mean_ante={h_eval['mean_ante']:.2f} "
        f"p90_ante={h_eval['p90_ante']:.1f} "
        f"blinds={h_eval['mean_blinds_won']:.2f} "
        f"ret={h_eval['avg_return']:.2f}",
        flush=True,
    )
    with (run_dir / "heuristic_baseline.json").open("w", encoding="utf-8") as f:
        json.dump(h_eval, f, indent=2)

    if args.eval_only:
        ckpt_path = args.checkpoint or (run_dir / "best.pt")
        if not ckpt_path.is_file():
            raise FileNotFoundError(f"Evaluation checkpoint not found: {ckpt_path}")
        ckpt = torch.load(ckpt_path, map_location=device, weights_only=False)
        model.cfg.check_observation_mode(ckpt)
        if ckpt.get("ema_model") is not None and not args.no_ema:
            print(f"[EVAL] Using EMA weights from {ckpt_path.name}", flush=True)
            model.load_state_dict(ckpt["ema_model"])
        else:
            model.load_state_dict(ckpt["model"])
        ev = evaluate_policy(
            model,
            num_episodes=eval_episodes,
            seed_offset=eval_seed_offset,
            stake=stake,
            deck=deck,
            max_steps=max_steps,
            reward_mode=reward_mode,
            deterministic=True,
            device=device,
            use_bf16=bool(cfg.get("bf16", True)),
            hybrid_solver_mode=args.hybrid_solver,
            search_macro=args.search_macro,
        )
        print(f"[CHECKPOINT {ckpt_path.name}] {json.dumps(ev, indent=2)}", flush=True)
        return

    bc_ref: BalatroActorCritic | None = None
    bc_best_path = run_dir / "bc_best.pt"
    latest_path = run_dir / "latest.pt"

    if not (args.resume and latest_path.exists()):
        init_ckpt = cfg.get("init_checkpoint")
        if init_ckpt:
            init_path = Path(str(init_ckpt))
            ckpt = torch.load(init_path, map_location=device, weights_only=False)
            use_ema_init = bool(cfg.get("init_use_ema", True))
            if use_ema_init and ckpt.get("ema_model") is not None:
                model.load_state_dict(ckpt["ema_model"])
                print(f"[INIT] Loaded EMA weights from init_checkpoint={init_path}", flush=True)
            else:
                model.load_state_dict(ckpt["model"])
                print(f"[INIT] Loaded init_checkpoint={init_path}", flush=True)
        if int(cfg.get("bc_updates", 400)) > 0:
            run_bc_pretrain(model, cfg, run_dir, device)
            if bc_best_path.exists():
                ckpt = torch.load(bc_best_path, map_location=device, weights_only=False)
                model.load_state_dict(ckpt["model"])
                bc_ref = copy.deepcopy(model).to(device)
        elif init_ckpt and float(cfg.get("bc_kl_coef", 0.0)) > 0.0:
            bc_ref = copy.deepcopy(model).to(device)

    run_ppo_train(model, cfg, run_dir, device, bc_ref=bc_ref, resume=args.resume)


if __name__ == "__main__":
    main()
