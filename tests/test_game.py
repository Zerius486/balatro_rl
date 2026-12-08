import json

import pytest
from balatro_rl import STAKE_NAMES, Game, card_label


def test_seed_reproduces_hand_and_hash():
    first = Game(seed=42, hand_size=8)
    second = Game(seed=42, hand_size=8)
    assert first.hand_ids() == second.hand_ids()
    assert first.state_hash() == second.state_hash()
    assert len(first.hand()) == 8
    assert first.deck_len() == 44


def test_play_returns_score_and_refills_hand():
    game = Game(seed=11, hand_size=8)
    score = json.loads(game.play([0, 1]))
    assert score["score"] > 0
    assert len(game.hand()) == 8
    assert game.deck_len() == 42


def test_invalid_actions_do_not_change_state():
    game = Game(seed=7, hand_size=8)
    before = game.state_hash()
    with pytest.raises(ValueError):
        game.play([])
    with pytest.raises(ValueError):
        game.play([0, 0])
    with pytest.raises(ValueError):
        game.play([99])
    assert game.state_hash() == before


def test_save_load_and_copy_continue_identically():
    game = Game(seed=99, hand_size=8)
    game.play([0, 1, 2])
    restored = Game.from_json(game.state_json())
    copied = game.copy()
    assert restored.state_hash() == game.state_hash()
    restored_score = json.loads(restored.play([0, 1]))
    game_score = json.loads(game.play([0, 1]))
    copied_score = json.loads(copied.play([0, 1]))
    assert restored_score == game_score == copied_score
    assert restored.state_hash() == game.state_hash() == copied.state_hash()


def test_default_stake_is_white():
    game = Game(seed=1)
    assert game.stake() == "white"
    rules = json.loads(game.stake_rules_json())
    assert rules["small_blind_reward"] is True
    assert rules["discard_modifier"] == 0


def test_all_stake_options_are_available():
    assert STAKE_NAMES == (
        "white",
        "red",
        "green",
        "black",
        "blue",
        "purple",
        "orange",
        "gold",
    )
    for stake in STAKE_NAMES:
        game = Game(seed=1, stake=stake)
        assert game.stake() == stake
        assert Game.from_json(game.state_json()).stake() == stake


def test_gold_stake_accumulates_all_modifiers():
    rules = json.loads(Game(seed=1, stake="gold").stake_rules_json())
    assert rules == {
        "small_blind_reward": False,
        "score_scaling_tier": 2,
        "eternal_jokers": True,
        "discard_modifier": -1,
        "perishable_jokers": True,
        "rental_jokers": True,
    }


def test_invalid_stake_is_rejected():
    with pytest.raises(ValueError, match="unknown stake"):
        Game(seed=1, stake="yellow")


def test_card_label():
    assert card_label((14, 3)) == "A♠"
    assert card_label((10, 0)) == "10♣"
    with pytest.raises(ValueError):
        card_label((1, 0))
