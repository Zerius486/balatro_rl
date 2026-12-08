"""从官方 card.lua 生成 Joker 状态、复制和重触发黄金向量。"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from balatro_lua_source import materialize_reference
from lua_joker_oracle import SCENARIOS, build_lua, lua_get
from lupa.luajit21 import LuaRuntime
from oracle_utils import write_json

STATEFUL_CASES = [
    {"joker": "j_gros_michel", "ability": {"mult": 15}},
    {"joker": "j_cavendish", "ability": {"x_mult": 3.0}},
    {"joker": "j_ramen", "ability": {"x_mult": 2.0}},
    {"joker": "j_popcorn", "ability": {"mult": 20.0}},
    {"joker": "j_ice_cream", "ability": {"chips": 100}},
    {"joker": "j_green_joker", "ability": {"mult": 7.0}},
    {"joker": "j_ride_the_bus", "ability": {"mult": 7.0}},
    {"joker": "j_trousers", "ability": {"mult": 7.0}},
    {"joker": "j_square", "ability": {"extra": {"chips": 16}}, "scenario": "four_cards"},
    {"joker": "j_supernova", "ability": {}, "played_this_round": 3},
    {"joker": "j_red_card", "ability": {"mult": 9.0}},
    {"joker": "j_flash", "ability": {"mult": 8.0}},
    {"joker": "j_fortune_teller", "ability": {}, "tarot_usage": 5},
    {"joker": "j_runner", "ability": {"extra": {"chips": 30}}, "scenario": "straight"},
    {"joker": "j_obelisk", "ability": {"x_mult": 1.6}, "most_played": "Flush"},
    {"joker": "j_hologram", "ability": {"x_mult": 1.75}},
    {"joker": "j_constellation", "ability": {"x_mult": 1.3}},
    {"joker": "j_glass", "ability": {"x_mult": 2.25}},
    {"joker": "j_campfire", "ability": {"x_mult": 1.5}},
    {"joker": "j_throwback", "ability": {"x_mult": 1.75}},
    {"joker": "j_hit_the_road", "ability": {"x_mult": 1.5}},
    {"joker": "j_castle", "ability": {"extra": {"chips": 21}}},
    {"joker": "j_ceremonial", "ability": {"mult": 12.0}},
    {"joker": "j_madness", "ability": {"x_mult": 1.5}},
    {"joker": "j_caino", "ability": {"x_mult": 2.0}},
    {"joker": "j_yorick", "ability": {"x_mult": 3.0}},
    {"joker": "j_lucky_cat", "ability": {"x_mult": 1.75}},
    {"joker": "j_vampire", "ability": {"x_mult": 1.4}},
    {"joker": "j_wee", "ability": {"extra": {"chips": 24}}},
    {"joker": "j_stone", "ability": {"stone_tally": 4}},
    {"joker": "j_steel_joker", "ability": {"steel_tally": 3}},
    {"joker": "j_stencil", "ability": {"x_mult": 3.0}, "joker_slots": 5},
    {"joker": "j_swashbuckler", "ability": {"mult": 7.0}},
    {"joker": "j_idol", "ability": {}, "idol": {"id": 14, "suit": "Spades"}},
]

COPY_CASES = [
    {"jokers": ["j_blueprint", "j_jolly"], "call_index": 0},
    {"jokers": ["j_jolly", "j_brainstorm"], "call_index": 1},
    {"jokers": ["j_blueprint", "j_blueprint", "j_jolly"], "call_index": 0},
    {"jokers": ["j_blueprint", "j_four_fingers"], "call_index": 0},
    {"jokers": ["j_four_fingers", "j_brainstorm"], "call_index": 1},
]

RETRIGGER_CASES = [
    {"joker": "j_dusk", "rank": 2, "face": False, "hands_left": 0},
    {"joker": "j_sock_and_buskin", "rank": 13, "face": True, "hands_left": 4},
    {"joker": "j_hack", "rank": 2, "face": False, "hands_left": 4},
    {"joker": "j_hanging_chad", "rank": 14, "face": False, "hands_left": 4},
    {"joker": "j_selzer", "rank": 14, "face": False, "hands_left": 4},
    {"joker": "j_mime", "rank": 14, "face": False, "hands_left": 4},
]


def reset_seed(lua: LuaRuntime, seed: str) -> None:
    lua.execute(
        "function reset_seed(seed) "
        "G.GAME.pseudorandom={seed=seed}; "
        "G.GAME.pseudorandom.hashed_seed=pseudohash(seed) end"
    )
    lua.globals().reset_seed(seed)


def make_joker(lua: LuaRuntime, content: dict, joker_id: str, ability: dict | None = None):
    item = content[joker_id]
    joker = lua.globals().make_joker(
        joker_id, item["name"], lua.table_from(item.get("config") or {})
    )
    joker.calculate_joker = lua.globals().Card.calculate_joker
    joker.add_to_deck = lua.globals().Card.add_to_deck
    joker.remove_from_deck = lua.globals().Card.remove_from_deck
    for key, value in (ability or {}).items():
        joker.ability[key] = lua.table_from(value) if isinstance(value, dict) else value
    return joker


def extract_result(lua: LuaRuntime, result) -> dict:
    if not result:
        return {"chips": 0, "mult": 0.0, "xmult": 1.0, "repetitions": 0}
    return {
        "chips": int(lua_get(result, "chip_mod", lua_get(result, "chips", 0)) or 0),
        "mult": float(lua_get(result, "mult_mod", lua_get(result, "mult", 0)) or 0),
        "xmult": float(
            lua_get(
                result,
                "x_mult_mod",
                lua_get(result, "Xmult_mod", lua_get(result, "x_mult", 1)),
            )
            or 1
        ),
        "repetitions": int(lua_get(result, "repetitions", 0) or 0),
    }


def generate(reference: Path, content_path: Path) -> dict:
    content_list = json.loads(content_path.read_text(encoding="utf-8"))["jokers"]
    content = {item["id"]: item for item in content_list}
    lua = build_lua(reference)
    scenarios = {
        **SCENARIOS,
        "four_cards": [(14, "Spades"), (14, "Hearts"), (13, "Clubs"), (2, "Spades")],
    }
    cases = []
    for spec in STATEFUL_CASES:
        reset_seed(lua, "STATEORACLE")
        scenario = spec.get("scenario", "pair")
        card_list = [lua.globals().make_play_card(rank, suit) for rank, suit in scenarios[scenario]]
        cards = lua.table_from(card_list)
        joker = make_joker(lua, content, spec["joker"], spec.get("ability"))
        lua.globals().G.jokers.cards = lua.table_from([joker])
        lua.globals().G.play.cards = cards
        lua.globals().G.hand.cards = cards
        lua.globals().G.GAME.current_round.most_played_poker_hand = spec.get("most_played", "Pair")
        lua.globals().G.GAME.hands["Pair"]["played_this_round"] = spec.get("played_this_round", 1)
        lua.globals().G.jokers.config = lua.table_from({"card_limit": spec.get("joker_slots", 5)})
        if "idol" in spec:
            lua.globals().G.GAME.current_round.idol_card = lua.table_from(spec["idol"])
        if "tarot_usage" in spec:
            lua.globals().G.GAME.consumeable_usage_total = lua.table_from(
                {"tarot": spec["tarot_usage"]}
            )
        poker_hands = lua.globals().evaluate_poker_hand(cards)
        hand_name = next(
            name
            for name in [
                "Flush Five",
                "Flush House",
                "Five of a Kind",
                "Straight Flush",
                "Four of a Kind",
                "Full House",
                "Flush",
                "Straight",
                "Three of a Kind",
                "Two Pair",
                "Pair",
                "High Card",
            ]
            if len(poker_hands[name]) > 0
        )
        scoring = poker_hands[hand_name][1]
        context = lua.table_from(
            {
                "cardarea": lua.globals().G.jokers,
                "joker_main": True,
                "full_hand": cards,
                "scoring_hand": lua.table_from(
                    [scoring[index] for index in range(1, len(scoring) + 1)]
                ),
                "poker_hands": poker_hands,
                "scoring_name": hand_name,
            }
        )
        if spec["joker"] == "j_idol":
            extracted = {"chips": 0, "mult": 0.0, "xmult": 1.0, "repetitions": 0}
            for index in range(1, len(scoring) + 1):
                individual = lua.table_from(
                    {
                        "cardarea": lua.globals().G.play,
                        "joker_main": False,
                        "individual": True,
                        "other_card": scoring[index],
                        "full_hand": cards,
                        "scoring_hand": lua.table_from(
                            [scoring[i] for i in range(1, len(scoring) + 1)]
                        ),
                        "poker_hands": poker_hands,
                        "scoring_name": hand_name,
                    }
                )
                result = lua.globals().Card.calculate_joker(joker, individual)
                part = extract_result(lua, result)
                extracted["chips"] += part["chips"]
                extracted["mult"] += part["mult"]
                extracted["xmult"] *= part["xmult"]
                extracted["repetitions"] += part["repetitions"]
        else:
            extracted = extract_result(lua, lua.globals().Card.calculate_joker(joker, context))
        cases.append(
            {
                "kind": "stateful",
                "joker": spec["joker"],
                "scenario": scenario,
                "ability": spec.get("ability", {}),
                **extracted,
            }
        )

    for spec in COPY_CASES:
        reset_seed(lua, "COPYORACLE")
        card_list = [lua.globals().make_play_card(rank, suit) for rank, suit in SCENARIOS["pair"]]
        cards = lua.table_from(card_list)
        jokers = [make_joker(lua, content, joker_id) for joker_id in spec["jokers"]]
        lua.globals().G.jokers.cards = lua.table_from(jokers)
        lua.globals().G.play.cards = cards
        lua.globals().G.hand.cards = cards
        poker_hands = lua.globals().evaluate_poker_hand(cards)
        context = lua.table_from(
            {
                "cardarea": lua.globals().G.jokers,
                "joker_main": True,
                "full_hand": cards,
                "scoring_hand": poker_hands["Pair"][1],
                "poker_hands": poker_hands,
                "scoring_name": "Pair",
            }
        )
        result = lua.globals().Card.calculate_joker(jokers[spec["call_index"]], context)
        cases.append(
            {
                "kind": "copy",
                "jokers": spec["jokers"],
                "call_index": spec["call_index"],
                **extract_result(lua, result),
            }
        )

    for spec in RETRIGGER_CASES:
        reset_seed(lua, "RETRIGGERORACLE")
        joker = make_joker(lua, content, spec["joker"])
        card = lua.globals().make_play_card(spec["rank"], "Spades", 1, spec["face"])
        lua.globals().G.GAME.current_round.hands_left = spec["hands_left"]
        context = lua.table_from(
            {
                "repetition": True,
                "cardarea": lua.globals().G.hand
                if spec["joker"] == "j_mime"
                else lua.globals().G.play,
                "other_card": card,
                "scoring_hand": lua.table_from([card]),
                "card_effects": lua.table_from([lua.table_from({"chips": 1})]),
            }
        )
        result = lua.globals().Card.calculate_joker(joker, context)
        cases.append(
            {
                "kind": "retrigger",
                "joker": spec["joker"],
                "rank": spec["rank"],
                "face": spec["face"],
                "hands_left": spec["hands_left"],
                **extract_result(lua, result),
            }
        )

    reset_seed(lua, "PROBABILITYORACLE")
    joker = make_joker(lua, content, "j_oops")
    lua.globals().G.GAME.probabilities = lua.table_from({"normal": 1.0, "gold": 0.5})
    joker.add_to_deck(joker)
    added = {
        "normal": float(lua.globals().G.GAME.probabilities["normal"]),
        "gold": float(lua.globals().G.GAME.probabilities["gold"]),
    }
    joker.remove_from_deck(joker)
    removed = {
        "normal": float(lua.globals().G.GAME.probabilities["normal"]),
        "gold": float(lua.globals().G.GAME.probabilities["gold"]),
    }
    cases.append(
        {
            "kind": "probability",
            "joker": "j_oops",
            "added": added,
            "removed": removed,
        }
    )
    return {"cases": cases}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--content", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument(
        "--output", type=Path, default=Path("crates/balatro_core/data/joker_state_golden.json")
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    result = generate(args.reference, args.content)
    write_json(args.output, result)
    print({"cases": len(result["cases"])})


if __name__ == "__main__":
    main()
