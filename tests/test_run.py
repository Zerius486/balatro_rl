import json

import pytest
from balatro_rl import STAKE_NAMES, RunGame


def test_run_starts_in_blind_select():
    run = RunGame(seed=42)
    assert run.phase() == "blind_select"
    assert run.ante() == 1
    assert run.blind() == "small"
    assert run.money() == 4
    assert len(run.hand()) == 0
    assert "select_blind" in run.legal_actions()


def test_select_blind_and_play():
    run = RunGame(seed=42)
    run.select_blind()
    assert run.phase() == "playing"
    assert run.hands_left() == 4
    score = json.loads(run.play([0, 1]))
    assert score["score"] > 0
    assert run.hands_left() == 3
    assert len(run.hand()) == json.loads(run.observation_json())["round_hand_size"]


def test_forced_blind_win_opens_shop_and_pack_flow():
    run = RunGame(seed=42)
    run.select_blind()
    state = json.loads(run.state_json())
    state["target_score"] = 1
    state["money"] = 100
    run = RunGame.from_json(json.dumps(state))
    run.play([0])
    assert run.phase() == "round_end"
    run.continue_run()
    assert run.phase() == "shop"

    state = json.loads(run.state_json())
    pack_index = next(
        index for index, item in enumerate(state["shop"]["items"]) if "Pack" in item["kind"]
    )
    state["shop"]["items"][pack_index]["kind"] = {"Pack": "CelestialNormal"}
    run = RunGame.from_json(json.dumps(state))
    run.buy(pack_index)
    assert run.phase() == "pack_open"
    run.open_pack(0)
    assert run.phase() == "shop"
    assert len(run.consumables()) == 0


def test_cash_out_advances_to_big_blind():
    run = RunGame(seed=42)
    run.select_blind()
    state = json.loads(run.state_json())
    state["target_score"] = 1
    run = RunGame.from_json(json.dumps(state))
    run.play([0])
    run.continue_run()
    run.cash_out()
    assert run.phase() == "blind_select"
    assert run.blind() == "big"


def test_all_stakes_are_selectable_and_persisted():
    for stake in STAKE_NAMES:
        run = RunGame(seed=1, stake=stake)
        assert run.stake() == stake
        assert RunGame.from_json(run.state_json()).stake() == stake


def test_balatro_compatible_rng_mode():
    run = RunGame.new_balatro("ABCDEFGH", stake="white", deck="red")
    assert run.rng_mode() == "balatro_compat"
    assert RunGame.from_json(run.state_json()).rng_mode() == "balatro_compat"
    assert RunGame(seed=1).rng_mode() == "native"


def test_invalid_stake_is_rejected():
    with pytest.raises(ValueError, match="unknown stake"):
        RunGame(seed=1, stake="yellow")


def test_observation_contains_phase_and_legal_actions():
    run = RunGame(seed=42)
    observation = json.loads(run.observation_json())
    assert observation["phase"] == "blind_select"
    assert observation["ante"] == 1
    assert observation["legal_actions"] == run.legal_actions()
    assert len(observation["hand"]) == 0


def test_challenge_and_endless_constructors():
    challenge = RunGame.new_challenge(seed=42, challenge="c_omelette_1")
    assert challenge.challenge() == "c_omelette_1"
    assert len(challenge.jokers()) == 5
    assert not challenge.endless()

    endless = RunGame.new_endless(seed=42, stake="white", deck="red")
    assert endless.endless()
    assert endless.challenge() is None


def test_boss_reroll_action_is_exposed():
    run = RunGame(seed=42)
    state = json.loads(run.state_json())
    state["blind"] = "boss"
    state["boss_rerolls"] = 1
    state["money"] = 20
    run = RunGame.from_json(json.dumps(state))
    assert "reroll_boss" in run.legal_actions()
    before = run.money()
    run.reroll_boss()
    assert run.money() == before - 10


def test_observation_includes_hand_levels_and_pending_pack_consumable():
    run = RunGame(seed=42)
    observation = json.loads(run.observation_json())
    assert observation["hand_levels"]["High Card"] == 1
    assert observation["hand_levels"]["Pair"] == 1
    assert len(observation["hand_levels"]) == 13
    assert observation["pending_pack_consumable"] is None

    state = json.loads(run.state_json())
    state["phase"] = "pack_open"
    state["hand"] = state["deck"]["cards"][:2]
    state["deck"]["cards"] = state["deck"]["cards"][2:]
    state["pack"] = {
        "kind": "ArcanaNormal",
        "options": [
            {
                "Consumable": {
                    "kind": {"Tarot": "Death"},
                    "edition": "None",
                    "sell_bonus": 0,
                }
            }
        ],
        "picks_left": 1,
        "picked": [],
    }
    run = RunGame.from_json(json.dumps(state))
    run.open_pack(0)
    assert run.phase() == "pack_target"
    target_obs = json.loads(run.observation_json())
    assert target_obs["pending_pack_consumable"]["option_index"] == 0
    assert target_obs["pending_pack_consumable"]["name"] == "Death"
