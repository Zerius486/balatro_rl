"""Tests for Rust Rayon VecEnv Python bindings, masking invariants, and PyTorch Actor-Critic."""

from __future__ import annotations

import numpy as np
import pytest
from balatro_rl.rl.vec_env import (
    CARD_ACTION_VOCAB,
    CARD_STOP,
    NUM_OPS,
    OP_PLAY,
    OP_SKIP_BLIND,
    OP_USE_CONSUMABLE,
    BalatroVecEnv,
    obs_to_torch,
)


def test_vec_env_schema_and_2000_heuristic_steps() -> None:
    vec = BalatroVecEnv(num_envs=8, seed=123, stake="white", deck="red", max_steps=64)
    assert vec.num_envs == 8
    assert vec.vocabs["num_ops"] == NUM_OPS
    assert vec.vocabs["card_action_vocab"] == CARD_ACTION_VOCAB

    obs = vec.reset()
    assert obs["global_scalars"].shape == (8, 96)
    assert obs["op_mask"].shape == (8, NUM_OPS)
    assert obs["op_mask"].dtype == np.uint8
    assert bool((obs["op_mask"].sum(axis=1) >= 1).all())

    saw_done = False
    for _ in range(250):
        actions = vec.heuristic_actions()
        obs, rewards, terminated, truncated, ep_info = vec.step(actions)
        assert rewards.shape == (8,)
        assert np.isfinite(rewards).all()
        assert terminated.shape == (8,)
        assert truncated.shape == (8,)
        assert bool((obs["op_mask"].sum(axis=1) >= 1).all())
        if ep_info["done"].any():
            saw_done = True
            assert (ep_info["ante"][ep_info["done"]] >= 1).all()

    assert saw_done, "expected at least one completed/truncated episode in 2000 steps"


def test_act_evaluate_consistency_and_smoke_updates() -> None:
    torch = pytest.importorskip("torch")
    from balatro_rl.rl.model import BalatroActorCritic, ModelConfig, compute_card_step_masks

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    use_bf16 = device.type == "cuda" and torch.cuda.is_bf16_supported()

    torch.manual_seed(0)
    vec = BalatroVecEnv(num_envs=8, seed=77, stake="white", deck="red", max_steps=128)
    obs_np = vec.reset()

    model = BalatroActorCritic(ModelConfig(d_model=64, num_layers=2, num_heads=4)).to(device)
    opt = torch.optim.AdamW(model.parameters(), lr=1e-3)

    # 1. Verify act() vs evaluate_actions() exact log_prob & value match across heuristic rollout
    model.eval()
    for step in range(20):
        obs_t = obs_to_torch(obs_np, device)
        with torch.no_grad():
            act_t, lp_act, ent_act, val_act, c_masks = model.act(obs_t, deterministic=False)
            lp_eval, ent_eval, val_eval, _ = model.evaluate_actions(obs_t, act_t, c_masks)

        assert torch.allclose(lp_act, lp_eval, atol=1e-5, rtol=1e-5), f"step {step} lp mismatch"
        assert torch.allclose(val_act, val_eval, atol=1e-5, rtol=1e-5), f"step {step} val mismatch"
        assert torch.allclose(ent_act["op"], ent_eval["op"], atol=1e-5)

        # Verify heuristic actions are 100% legal under compute_card_step_masks
        h_np = vec.heuristic_actions()
        h_t = {k: torch.from_numpy(v).to(device=device, dtype=torch.long) for k, v in h_np.items()}
        h_masks = compute_card_step_masks(obs_t, h_t["op_type"], h_t["slot_primary"], h_t["cards"])
        assert bool(obs_t["op_mask"][torch.arange(8, device=device), h_t["op_type"]].all())
        for k_step in range(5):
            active = h_masks[:, k_step, :].any(dim=-1)
            if active.any():
                chosen = h_t["cards"][active, k_step]
                legal = h_masks[active, k_step, :].gather(1, chosen.unsqueeze(1)).squeeze(1)
                assert bool(legal.all()), f"illegal heuristic card pick at step {step} k={k_step}"

        obs_np, _, _, _, _ = vec.step(h_np)

    # 2. One BC gradient step + one PPO gradient step (including CUDA BF16 if available)
    model.train()
    obs_t = obs_to_torch(obs_np, device)
    h_np = vec.heuristic_actions()
    h_t = {k: torch.from_numpy(v).to(device=device, dtype=torch.long) for k, v in h_np.items()}
    h_masks = compute_card_step_masks(obs_t, h_t["op_type"], h_t["slot_primary"], h_t["cards"])

    opt.zero_grad(set_to_none=True)
    with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
        bc_loss, bc_metrics = model.bc_loss(obs_t, h_t, h_masks)
    assert torch.isfinite(bc_loss)
    bc_loss.backward()
    for p in model.parameters():
        if p.grad is not None:
            assert torch.isfinite(p.grad).all()
    opt.step()
    assert np.isfinite(bc_metrics["bc_loss"])

    with torch.no_grad(), torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
        act_t, old_lp, _, _, c_masks = model.act(obs_t, deterministic=False)

    opt.zero_grad(set_to_none=True)
    with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
        new_lp, ent, val, _ = model.evaluate_actions(obs_t, act_t, c_masks)
    ratio = (new_lp - old_lp).exp()
    loss = -(ratio * 1.0).mean() + 0.5 * (val.float() - 1.0).pow(2).mean() - 0.01 * ent["op"].mean()
    assert torch.isfinite(loss)
    loss.backward()
    for p in model.parameters():
        if p.grad is not None:
            assert torch.isfinite(p.grad).all()
    opt.step()


def test_cerulean_bell_and_aura_card_step_masks() -> None:
    torch = pytest.importorskip("torch")
    from balatro_rl.rl.model import _card_target_specs, _step_card_mask, _update_card_loop_state

    bsz = 2
    obs = {
        "cons_target_bounds": torch.zeros((bsz, 8, 2), dtype=torch.long),
        "cons_aura_mask": torch.zeros((bsz, 8), dtype=torch.bool),
        "pending_target_bounds": torch.zeros((bsz, 2), dtype=torch.long),
        "pending_is_aura": torch.zeros((bsz,), dtype=torch.bool),
        "forced_card_slot": torch.tensor([3, -1], dtype=torch.long),
        "hand_present": torch.tensor(
            [[True] * 5 + [False] * 11, [True] * 5 + [False] * 11], dtype=torch.bool
        ),
        "hand_aura_ok": torch.tensor(
            [[True] * 5 + [False] * 11, [False, True, False, True, False] + [False] * 11],
            dtype=torch.bool,
        ),
    }
    obs["cons_target_bounds"][1, 0] = torch.tensor([1, 1])
    obs["cons_aura_mask"][1, 0] = True

    op_type = torch.tensor([OP_PLAY, OP_USE_CONSUMABLE], dtype=torch.long)
    slot_primary = torch.tensor([0, 0], dtype=torch.long)

    card_active, min_c, max_c, is_aura, forced_slot = _card_target_specs(
        obs, op_type, slot_primary
    )
    chosen = torch.zeros((bsz, 16), dtype=torch.bool)
    stopped = ~card_active
    forced_picked = torch.zeros((bsz,), dtype=torch.bool)

    # Step 0: Aura env[1] must only allow indices 1 and 3; Cerulean Bell env[0] cannot STOP at step 0
    m0, a0 = _step_card_mask(
        0,
        card_active,
        min_c,
        max_c,
        is_aura,
        forced_slot,
        chosen,
        stopped,
        forced_picked,
        obs["hand_present"],
        obs["hand_aura_ok"],
    )
    assert bool(a0.all())
    assert not bool(m0[0, CARD_STOP])
    assert m0[1, :5].tolist() == [False, True, False, True, False]
    assert not bool(m0[1, CARD_STOP])

    # Simulate env[0] picking 4 non-forced cards [0, 1, 2, 4] -> step 4 must force slot 3!
    for k, pick0 in enumerate([0, 1, 2, 4]):
        chosen, stopped, forced_picked = _update_card_loop_state(
            torch.tensor([pick0, 1 if k == 0 else CARD_STOP], dtype=torch.long),
            torch.tensor([True, k == 0], dtype=torch.bool),
            forced_slot,
            chosen,
            stopped,
            forced_picked,
        )
        mk, _ = _step_card_mask(
            k + 1,
            card_active,
            min_c,
            max_c,
            is_aura,
            forced_slot,
            chosen,
            stopped,
            forced_picked,
            obs["hand_present"],
            obs["hand_aura_ok"],
        )
        if k < 3:
            # STOP must still be blocked while forced card 3 is unpicked!
            assert not bool(mk[0, CARD_STOP])
        else:
            # Step 4 (k == max_c - 1) MUST force slot 3 uniquely!
            assert mk[0, :16].sum().item() == 1
            assert bool(mk[0, 3])
            assert not bool(mk[0, CARD_STOP])


def test_sts2_reward_mode_and_failure_restarts_python() -> None:
    vec = BalatroVecEnv(
        num_envs=32,
        seed=555,
        stake="white",
        deck="red",
        max_steps=512,
        reward_mode="sts2",
        failure_restart_prob=0.5,
    )
    vec.reset()
    vec.set_shaping_scale(0.2)
    saw_restarted = False
    for _ in range(320):
        actions = vec.heuristic_actions()
        _, rewards, _, _, ep_info = vec.step(actions)
        assert np.isfinite(rewards).all()
        if bool(ep_info["done"].any()) and bool((ep_info["done"] & ep_info["is_restarted"]).any()):
            saw_restarted = True
    assert saw_restarted, "expected failure-driven restart episodes in Python VecEnv"


def test_ppo_critic_warmup_and_target_kl(tmp_path) -> None:
    torch = pytest.importorskip("torch")
    from balatro_rl.rl.model import BalatroActorCritic, ModelConfig
    from balatro_rl.rl.ppo import run_ppo_train

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    model = BalatroActorCritic(ModelConfig(d_model=64, num_layers=2, num_heads=4)).to(device)
    cfg = {
        "stake": "white",
        "deck": "red",
        "num_envs": 8,
        "num_steps": 8,
        "total_ppo_steps": 128,
        "minibatch_size": 32,
        "ppo_epochs": 2,
        "reward_mode": "sts2",
        "failure_restart_prob": 0.35,
        "ret_scale": 1.5,
        "critic_warmup_updates": 1,
        "target_kl": 0.03,
        "bc_kl_coef": 0.03,
        "bc_kl_decay_updates": 10,
        "eval_interval": 2,
        "eval_episodes": 4,
        "log_interval": 1,
        "bf16": torch.cuda.is_available() and torch.cuda.is_bf16_supported(),
    }
    ev = run_ppo_train(model, cfg, tmp_path, device, bc_ref=model, resume=False)
    assert "win_rate" in ev and "mean_ante" in ev


def test_vec_env_solver_actions_smoke() -> None:
    vec = BalatroVecEnv(num_envs=4, seed=42, stake="white", deck="red", max_steps=128)
    obs = vec.reset()
    assert bool((obs["op_mask"].sum(axis=1) >= 1).all())

    for _ in range(60):
        actions = vec.solver_actions(mode="fast")
        obs, rewards, _, _, _ = vec.step(actions)
        assert np.isfinite(rewards).all()
        assert bool((obs["op_mask"].sum(axis=1) >= 1).all())

    with pytest.raises(ValueError, match="unknown solver mode"):
        vec.solver_actions(mode="invalid")


def test_lookahead_only_changes_simulated_scores_and_survives_forks() -> None:
    from balatro_rl.rl.vec_env import OP_SELECT_BLIND

    enabled = BalatroVecEnv(4, seed=123, max_steps=2)
    disabled = BalatroVecEnv(4, seed=123, max_steps=2, lookahead=False)
    assert enabled.schema == disabled.schema
    for vec in (enabled, disabled):
        vec.reset()
    select = {
        "op_type": np.full(4, OP_SELECT_BLIND, dtype=np.int32),
        "slot_primary": np.zeros(4, dtype=np.int32),
        "slot_secondary": np.zeros(4, dtype=np.int32),
        "cards": np.full((4, 5), CARD_STOP, dtype=np.int32),
    }
    for _ in range(2):
        expected = enabled.step(select)[0]
        actual = disabled.step(select)[0]
        assert expected["extra_global_scalars"][:, :26].any()
        assert not actual["extra_global_scalars"][:, :26].any()
        for key in expected:
            if key != "extra_global_scalars":
                np.testing.assert_array_equal(expected[key], actual[key])
        np.testing.assert_array_equal(
            expected["extra_global_scalars"][:, 26:], actual["extra_global_scalars"][:, 26:]
        )
        fork = disabled.fork_sanitized_batch([0, 1], [10, 11])
        assert not fork.lookahead
        assert not fork.current_obs()["extra_global_scalars"][:, :26].any()
        actions = enabled.heuristic_actions()
        for vec in (enabled, disabled):
            assert vec.step(actions)[3].all()


def test_policy_lookahead_defaults_and_legacy_checkpoint() -> None:
    pytest.importorskip("torch")
    from balatro_rl.rl.model import ModelConfig

    assert not ModelConfig().lookahead_enabled
    assert ModelConfig(use_v3_features=True).lookahead_enabled
    legacy = {"model_cfg": {"use_v3_features": True}}
    ModelConfig(use_v3_features=True).check_observation_mode(legacy)
    cfg = ModelConfig(use_v3_features=True, use_lookahead=False)
    assert not cfg.lookahead_enabled
    with pytest.raises(ValueError, match="lookahead"):
        cfg.check_observation_mode(legacy)


def test_v3_obs_fields_and_shapes() -> None:
    vec = BalatroVecEnv(num_envs=4, seed=77, stake="white", deck="red", max_steps=128)
    assert vec.schema["vocabs"]["hand_type_vocab"] == 14
    obs = vec.reset()

    assert obs["extra_global_scalars"].shape == (4, 40)
    assert obs["extra_global_scalars"].dtype == np.float32
    assert np.isfinite(obs["extra_global_scalars"]).all()

    assert obs["extra_global_ids"].shape == (4, 4)
    assert obs["extra_global_ids"].dtype == np.int32
    assert set(np.unique(obs["extra_global_ids"][:, 3]).tolist()).issubset({0, 1})

    assert obs["joker_target_ids"].shape == (4, 16, 3)
    assert obs["joker_target_ids"].dtype == np.int32

    assert obs["hand_extra_scalars"].shape == (4, 16, 4)
    assert obs["hand_extra_scalars"].dtype == np.float32
    assert np.isfinite(obs["hand_extra_scalars"]).all()
    assert obs["pack_scalars"].shape == (4, 5, 7)

    for _ in range(10):
        obs, rewards, _, _, _ = vec.step(vec.heuristic_actions())
        assert np.isfinite(rewards).all()
        assert np.isfinite(obs["extra_global_scalars"]).all()
        assert np.isfinite(obs["hand_extra_scalars"]).all()


def test_v3_spirenet_model_and_ppo_smoke(tmp_path) -> None:
    torch = pytest.importorskip("torch")
    from balatro_rl.rl.model import BalatroActorCritic, ModelConfig, distributional_value_loss
    from balatro_rl.rl.ppo import run_ppo_train
    from balatro_rl.rl.vec_env import obs_to_torch

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")

    # 1. Verify v2 backward compatibility on v3 environment observations
    v2_model = BalatroActorCritic(ModelConfig()).to(device)
    vec = BalatroVecEnv(num_envs=4, seed=12, reward_mode="sts2")
    obs_t = obs_to_torch(vec.reset(), device)
    act_v2, lp_v2, _, val_v2, masks_v2 = v2_model.act(obs_t, deterministic=False)
    ev_lp_v2, _, ev_val_v2, _ = v2_model.evaluate_actions(obs_t, act_v2, masks_v2)
    assert lp_v2.shape == (4,) and ev_lp_v2.shape == (4,)
    assert val_v2.shape == (4,) and ev_val_v2.shape == (4,)

    # 2. Verify v3 SpireNet features + 51-bin Symlog Distributional Critic + Aux Heads + macro explore
    cfg_v3 = ModelConfig(
        d_model=64,
        num_layers=2,
        num_heads=4,
        use_v3_features=True,
        num_value_bins=51,
        use_aux_heads=True,
    )
    model = BalatroActorCritic(cfg_v3).to(device)
    assert model._joker_catalog.shape == (152, 8)
    assert float(model._joker_catalog[1].abs().sum().item()) > 0.0

    act_v3, lp_v3, _, val_v3, masks_v3 = model.act(
        obs_t, deterministic=False, macro_explore_eps=0.1
    )
    assert torch.isfinite(lp_v3).all() and torch.isfinite(val_v3).all()
    ev_lp_v3, _, ev_val_v3, details = model.evaluate_actions(
        obs_t, act_v3, masks_v3, macro_explore_eps=0.1
    )
    torch.testing.assert_close(ev_lp_v3, lp_v3)
    assert ev_lp_v3.shape == (4,) and ev_val_v3.shape == (4,)
    assert torch.isfinite(ev_lp_v3).all() and torch.isfinite(ev_val_v3).all()
    assert details["value_logits"].shape == (4, 51)
    assert details["aux_pred"].shape == (4, 3)
    d_loss = distributional_value_loss(
        details["value_logits"], torch.tensor([0.0, 1.5, -0.5, 10.0], device=device), model.value_bin_centers
    )
    assert torch.isfinite(d_loss) and float(d_loss.item()) > 0.0

    ppo_cfg = {
        "seed": 3,
        "stake": "white",
        "deck": "red",
        "num_envs": 8,
        "num_steps": 8,
        "total_ppo_steps": 128,
        "minibatch_size": 32,
        "ppo_epochs": 2,
        "reward_mode": "sts2",
        "failure_restart_prob": 0.2,
        "bc_updates": 0,
        "bc_kl_coef": 0.0,
        "gae_lambda": 0.95,
        "gae_lambda_combat": 0.94,
        "gae_lambda_macro": 0.985,
        "macro_explore_eps": 0.1,
        "macro_explore_min_eps": 0.01,
        "aux_coef": 0.1,
        "ema_decay": 0.99,
        "eval_interval": 1,
        "eval_episodes": 4,
        "log_interval": 1,
        "bf16": torch.cuda.is_available() and torch.cuda.is_bf16_supported(),
    }
    ev = run_ppo_train(model, ppo_cfg, tmp_path, device, bc_ref=None, resume=False)
    assert "win_rate" in ev and "mean_ante" in ev
    assert (tmp_path / "best.pt").exists()
    assert (tmp_path / "latest.pt").exists()


def test_sts3_reward_and_fork_sanitized_batch_python() -> None:
    vec = BalatroVecEnv(
        num_envs=8,
        seed=99,
        stake="gold",
        deck="red",
        max_steps=128,
        reward_mode="sts3",
        failure_restart_prob=0.0,
    )
    obs = vec.reset()
    cur = vec.current_obs()
    assert np.array_equal(obs["global_scalars"], cur["global_scalars"])
    assert np.array_equal(obs["op_mask"], cur["op_mask"])

    skip_act = {
        "op_type": np.full((8,), OP_SKIP_BLIND, dtype=np.int32),
        "slot_primary": np.zeros((8,), dtype=np.int32),
        "slot_secondary": np.zeros((8,), dtype=np.int32),
        "cards": np.full((8, 5), CARD_STOP, dtype=np.int32),
    }
    obs, rew, _, _, _ = vec.step(skip_act)
    assert np.allclose(rew, 0.0)

    forked = vec.fork_sanitized_batch([0, 0, 3, 3], [1001, 1001, 2002, 2002])
    assert forked.num_envs == 4
    f_obs = forked.current_obs()
    assert np.array_equal(f_obs["global_scalars"][0], f_obs["global_scalars"][1])
    assert np.array_equal(f_obs["global_scalars"][2], f_obs["global_scalars"][3])
    for _ in range(10):
        h_act = forked.heuristic_actions()
        _, f_rew, _, _, _ = forked.step(h_act)
        assert np.isfinite(f_rew).all()


def test_exit_search_and_ppo_smoke(tmp_path) -> None:
    import json

    torch = pytest.importorskip("torch")
    from balatro_rl.rl.exit_search import MacroExitBuffer
    from balatro_rl.rl.model import BalatroActorCritic, ModelConfig
    from balatro_rl.rl.ppo import run_ppo_train

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")

    # 1. Verify MacroExitBuffer fixed-batch sampling both below and above batch_size
    buf = MacroExitBuffer(max_size=16)
    vec = BalatroVecEnv(num_envs=4, seed=7, stake="gold", reward_mode="sts3")
    obs0 = vec.reset()
    dummy_act = {
        "op_type": 0,
        "slot_primary": 0,
        "slot_secondary": 0,
        "cards": np.full((5,), CARD_STOP, dtype=np.int32),
    }
    dummy_mask = np.zeros((5, CARD_ACTION_VOCAB), dtype=bool)
    buf.add_samples(obs0, [0, 1], [dummy_act, dummy_act], [dummy_mask, dummy_mask], [0.5, 0.8], [1.0, 2.0])
    assert len(buf) == 2
    s_obs, s_act, s_m, s_q, s_w = buf.sample(8, device)
    assert s_obs["global_scalars"].shape == (8, 96)
    assert s_act["op_type"].shape == (8,)
    assert s_m.shape == (8, 5, CARD_ACTION_VOCAB)
    assert s_q.shape == (8,) and s_w.shape == (8,)

    # 2. Run 3-update PPO + ExIt smoke test
    cfg_v4 = ModelConfig(
        d_model=64,
        num_layers=2,
        num_heads=4,
        use_v3_features=True,
        num_value_bins=51,
        use_aux_heads=True,
    )
    model = BalatroActorCritic(cfg_v4).to(device)
    ppo_cfg = {
        "seed": 11,
        "stake": "gold",
        "deck": "red",
        "num_envs": 8,
        "num_steps": 8,
        "total_ppo_steps": 192,
        "minibatch_size": 32,
        "ppo_epochs": 2,
        "reward_mode": "sts3",
        "failure_restart_prob": 0.0,
        "critic_warmup_updates": 1,
        "bc_updates": 0,
        "bc_kl_coef": 0.0,
        "aux_coef": 0.1,
        "ema_decay": 0.99,
        "exit_coef": 0.05,
        "exit_vf_coef": 0.15,
        "exit_refresh_interval": 1,
        "exit_num_roots": 4,
        "exit_max_candidates": 4,
        "exit_num_worlds": 2,
        "exit_horizon": 12,
        "exit_buffer_size": 128,
        "exit_min_samples": 1,
        "exit_batch_size": 16,
        "exit_min_advantage": 0.01,
        "eval_interval": 3,
        "eval_episodes": 4,
        "log_interval": 1,
        "bf16": torch.cuda.is_available() and torch.cuda.is_bf16_supported(),
    }
    ev = run_ppo_train(model, ppo_cfg, tmp_path, device, bc_ref=None, resume=False)
    assert "win_rate" in ev and "mean_ante" in ev
    rows = [json.loads(line) for line in (tmp_path / "metrics.jsonl").read_text().splitlines() if line.strip()]
    ppo_rows = [r for r in rows if r.get("phase") == "ppo"]
    assert len(ppo_rows) == 3
    last_ppo = ppo_rows[-1]
    assert last_ppo["exit_buf"] > 0
    assert np.isfinite(last_ppo["exit_pi_loss"])
    assert np.isfinite(last_ppo["exit_vf_loss"])


def test_search_bootstraps_at_horizon_but_not_episode_limit(monkeypatch) -> None:
    torch = pytest.importorskip("torch")
    from balatro_rl.rl.exit_search import evaluate_macro_candidates
    from balatro_rl.rl.model import BalatroActorCritic, ModelConfig

    model = BalatroActorCritic(ModelConfig(d_model=32, num_layers=1, num_heads=4))
    monkeypatch.setattr(model, "predict_value", lambda cls: (cls.new_full((len(cls),), 2), None))
    skip = {
        "op_type": OP_SKIP_BLIND,
        "slot_primary": 0,
        "slot_secondary": 0,
        "cards": [CARD_STOP] * 5,
    }
    batch = {k: np.asarray([v], dtype=np.int32) for k, v in skip.items()}
    candidates = [[(skip, np.zeros((5, CARD_ACTION_VOCAB), dtype=bool))]]
    for limit, expected in [(2, -0.5), (3, 1.8)]:
        vec = BalatroVecEnv(1, seed=99, stake="gold", max_steps=limit, reward_mode="sts3")
        vec.reset()
        vec.step(batch)
        q = evaluate_macro_candidates(
            vec,
            [0],
            candidates,
            model,
            torch.device("cpu"),
            False,
            gamma=0.9,
            horizon=1,
            num_worlds=2,
        )
        assert q[0][0] == pytest.approx(expected)
        with pytest.warns(DeprecationWarning):
            fork = vec.fork_sanitized_batch([0], [1001], max_steps=48)
        assert fork.max_steps == limit
        for parent, child in zip(vec.step(batch)[1:4], fork.step(batch)[1:4], strict=True):
            np.testing.assert_array_equal(parent, child)


def test_masked_mixture_log_prob_entropy_and_gradients() -> None:
    torch = pytest.importorskip("torch")
    from balatro_rl.rl.model import _masked_categorical

    logits = torch.tensor([[0.0, -1000.0, 10.0]] * 4, requires_grad=True)
    mask = torch.tensor([[True, True, False]] * 3 + [[False] * 3])
    eps = torch.tensor([0.0, 0.2, 1.0, 0.2])
    _, lp, entropy = _masked_categorical(
        logits, mask, action=torch.tensor([1, 1, 1, 0]), explore_eps=eps
    )
    torch.testing.assert_close(lp, torch.tensor([-1000.0, np.log(0.1), np.log(0.5), 0.0]).float())
    assert entropy[1].item() == pytest.approx(-0.9 * np.log(0.9) - 0.1 * np.log(0.1))
    assert entropy[3].item() == 0.0
    (lp + entropy).sum().backward()
    assert torch.isfinite(logits.grad).all()
    assert not logits.grad[:, 2].any()


@pytest.mark.parametrize("eps", [0.0, 0.008, 0.1, 1.0])
def test_exploration_replay_ratio_is_one(eps) -> None:
    torch = pytest.importorskip("torch")
    from balatro_rl.rl.model import BalatroActorCritic, ModelConfig

    torch.manual_seed(1)
    model = BalatroActorCritic(ModelConfig(d_model=32, num_layers=1, num_heads=4))
    vec = BalatroVecEnv(8, seed=12)
    raw = vec.reset()
    for _ in range(12):
        obs = obs_to_torch(raw, torch.device("cpu"))
        model.eval()
        with torch.no_grad():
            actions, old_lp, old_entropy, _, masks = model.act(obs, macro_explore_eps=eps)
        model.train()
        lp, entropy, _, _ = model.evaluate_actions(obs, actions, masks, macro_explore_eps=eps)
        torch.testing.assert_close((lp - old_lp).exp(), torch.ones_like(lp), atol=1e-5, rtol=1e-5)
        for key in entropy:
            torch.testing.assert_close(entropy[key], old_entropy[key], atol=1e-5, rtol=1e-5)
        raw, *_ = vec.step(vec.heuristic_actions())


@pytest.mark.parametrize("source", ["embedded", "legacy_bc", "legacy_init", "missing_bc", "no_teacher"])
def test_resume_restores_bc_teacher_and_rollout_epsilon(tmp_path, source) -> None:
    import json

    torch = pytest.importorskip("torch")
    from balatro_rl.rl.model import BalatroActorCritic, ModelConfig
    from balatro_rl.rl.ppo import run_ppo_train

    torch.manual_seed(42)
    device = torch.device("cpu")
    architecture = ModelConfig(d_model=32, num_layers=1, num_heads=4)
    model = BalatroActorCritic(architecture)
    teacher = BalatroActorCritic(architecture)
    with torch.no_grad():
        teacher.op_head[-1].bias[OP_SKIP_BLIND] += 8.0
    cfg = {
        "num_envs": 8,
        "num_steps": 1,
        "total_ppo_steps": 8,
        "minibatch_size": 8,
        "ppo_epochs": 1,
        "eval_episodes": 2,
        "max_steps": 2,
        "bc_kl_coef": 0.05,
        "bc_kl_decay_updates": 10,
        "macro_explore_eps": 0.5,
        "macro_explore_min_eps": 0.5,
        "bf16": False,
        "bc_updates": 1,
    }
    if source == "legacy_init":
        cfg.update(bc_updates=0, init_checkpoint=str(tmp_path / "init.pt"), init_use_ema=True)
    if source == "no_teacher":
        cfg["bc_updates"] = 0
        teacher = None
    run_ppo_train(model, cfg, tmp_path, device, bc_ref=teacher)
    path = tmp_path / "latest.pt"
    state = torch.load(path, map_location=device, weights_only=False)
    if source not in {"embedded", "no_teacher"}:
        ref = state.pop("bc_ref")
        torch.save(state, path)
        if source == "legacy_bc":
            torch.save({"model": ref}, tmp_path / "bc_best.pt")
        elif source == "legacy_init":
            torch.save({"model": state["model"], "ema_model": ref}, cfg["init_checkpoint"])
    cfg["total_ppo_steps"] = 16
    if source == "missing_bc":
        with pytest.raises(FileNotFoundError, match="bc_best.pt"):
            run_ppo_train(BalatroActorCritic(architecture), cfg, tmp_path, device, resume=True)
        return
    run_ppo_train(BalatroActorCritic(architecture), cfg, tmp_path, device, resume=True)
    restored = torch.load(path, map_location=device, weights_only=False)
    assert restored["update"] == 2
    if teacher is None:
        assert restored["bc_ref"] is None
    else:
        for key, value in teacher.state_dict().items():
            torch.testing.assert_close(restored["bc_ref"][key], value)
    rows = [json.loads(line) for line in (tmp_path / "metrics.jsonl").read_text().splitlines()]
    updates = [row for row in rows if row["phase"] == "ppo"]
    assert len(updates) == 2
    for row in updates:
        assert (row["bc_kl"] > 0) == (teacher is not None)
        assert row["approx_kl"] == 0.0
