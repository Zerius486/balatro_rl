"""生成 Balatro Joker 计分无界面黄金向量。

加载官方 calculate_joker，用 mock 扑克牌和 G 状态覆盖可独立计算的 Joker。
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from balatro_lua_source import materialize_reference
from lupa import LuaError
from lupa.luajit21 import LuaRuntime
from oracle_utils import write_json

SCENARIOS = {
    "pair": [(14, "Spades"), (14, "Hearts"), (13, "Clubs"), (12, "Diamonds"), (2, "Spades")],
    "two_pair": [(14, "Spades"), (14, "Hearts"), (13, "Clubs"), (13, "Diamonds"), (2, "Spades")],
    "three": [(14, "Spades"), (14, "Hearts"), (14, "Clubs"), (13, "Diamonds"), (2, "Spades")],
    "straight": [(5, "Spades"), (6, "Hearts"), (7, "Clubs"), (8, "Diamonds"), (9, "Spades")],
    "flush": [(14, "Spades"), (13, "Spades"), (12, "Spades"), (11, "Spades"), (2, "Spades")],
    "full_house": [(14, "Spades"), (14, "Hearts"), (14, "Clubs"), (13, "Diamonds"), (13, "Spades")],
    "four": [(14, "Spades"), (14, "Hearts"), (14, "Clubs"), (14, "Diamonds"), (13, "Spades")],
    "straight_flush": [(9, "Spades"), (8, "Spades"), (7, "Spades"), (6, "Spades"), (5, "Spades")],
    "high_card": [(14, "Spades"), (13, "Hearts"), (12, "Clubs"), (11, "Diamonds"), (2, "Spades")],
}

JOKERS = [
    "j_joker",
    "j_greedy_joker",
    "j_lusty_joker",
    "j_wrathful_joker",
    "j_gluttonous_joker",
    "j_jolly",
    "j_zany",
    "j_mad",
    "j_crazy",
    "j_droll",
    "j_sly",
    "j_wily",
    "j_clever",
    "j_devious",
    "j_crafty",
    "j_half",
    "j_banner",
    "j_mystic_summit",
    "j_misprint",
    "j_blue_joker",
    "j_abstract",
    "j_bull",
    "j_bootstraps",
    "j_raised_fist",
    "j_shoot_the_moon",
    "j_stuntman",
    "j_walkie_talkie",
    "j_scholar",
    "j_smiley",
    "j_scary_face",
    "j_fibonacci",
    "j_even_steven",
    "j_odd_todd",
    "j_arrowhead",
    "j_onyx_agate",
    "j_duo",
    "j_trio",
    "j_family",
    "j_order",
    "j_tribe",
    "j_triboulet",
    "j_photograph",
    "j_blackboard",
    "j_flower_pot",
    "j_drivers_license",
    "j_baron",
    "j_ancient",
    "j_seeing_double",
    "j_runner",
    "j_acrobat",
    "j_supernova",
    "j_loyalty_card",
]

MAIN_ONLY = {
    "j_joker",
    "j_jolly",
    "j_zany",
    "j_mad",
    "j_crazy",
    "j_droll",
    "j_sly",
    "j_wily",
    "j_clever",
    "j_devious",
    "j_crafty",
    "j_half",
    "j_banner",
    "j_mystic_summit",
    "j_misprint",
    "j_blue_joker",
    "j_abstract",
    "j_bull",
    "j_bootstraps",
    "j_stuntman",
    "j_duo",
    "j_trio",
    "j_family",
    "j_order",
    "j_tribe",
    "j_blackboard",
    "j_flower_pot",
    "j_drivers_license",
    "j_seeing_double",
    "j_runner",
    "j_acrobat",
    "j_supernova",
    "j_loyalty_card",
}
SCORING_ONLY = {
    "j_greedy_joker",
    "j_lusty_joker",
    "j_wrathful_joker",
    "j_gluttonous_joker",
    "j_walkie_talkie",
    "j_scholar",
    "j_smiley",
    "j_scary_face",
    "j_fibonacci",
    "j_even_steven",
    "j_odd_todd",
    "j_arrowhead",
    "j_onyx_agate",
    "j_triboulet",
    "j_photograph",
    "j_ancient",
}
HELD_ONLY = {"j_baron", "j_shoot_the_moon", "j_raised_fist"}

HANDS = [
    "High Card",
    "Pair",
    "Two Pair",
    "Three of a Kind",
    "Straight",
    "Flush",
    "Full House",
    "Four of a Kind",
    "Straight Flush",
    "Five of a Kind",
    "Flush House",
    "Flush Five",
]


def build_lua(reference: Path) -> LuaRuntime:
    lua = LuaRuntime(unpack_returned_tuples=True)
    lua.execute(
        """
        G = {
          GAME = {hands = {}, hands_played = 0, dollars = 10, probabilities = {normal = 1},
            round_resets = {ante = 1}, current_round = {discards_left = 3,
            hands_left = 4, discards_used = 0, hands_played = 0,
            most_played_poker_hand = 'Pair', ancient_card = {suit = 'Spades'}},
            used_vouchers = {}, modifiers = {}, pseudorandom = {}},
          FUNCS = {}, C = {}, I = {CARD = {}}, P_CENTERS = {}, P_CARDS = {},
          P_CENTER_POOLS = {}, P_JOKER_RARITY_POOLS = {}, ARGS = {TEMP_POOL = {}},
          SETTINGS = {}, jokers = {cards = {}}, play = {cards = {}},
          hand = {cards = {}}, deck = {cards = {}}, consumeables = {cards = {}, config = {card_limit = 2}},
          E_MANAGER = {add_event = function() end}
        }
        Moveable = {extend = function() return {} end}
        EMPTY = function() return {} end
        check_for_unlock = function() end
        delay = function() end
        card_eval_status_text = function() end
        juice_card_until = function() end
        poll_edition = function() return nil end
        """
    )
    lua.execute((reference / "functions/misc_functions.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "card.lua").read_text(encoding="utf-8"))
    lua.execute(
        """
        find_joker = function() return {} end
        G.P_CENTERS.e_base = {discovered = true}
        localize = function(value) return value end
        card_eval_status_text = function() end
        function make_play_card(id, suit)
          return {
            base = {id = id, nominal = id, suit = suit},
            config = {center = {key = 'c_base'}},
            ability = {set = 'Default', name = 'Base'}, debuff = false,
            get_id = function(self) return self.base.id end,
            get_nominal = function(self) return self.base.nominal end,
            is_suit = function(self, wanted) return self.base.suit == wanted end,
            is_face = function(self) return self.base.id >= 11 and self.base.id <= 13 end
          }
        end
        function make_joker(key, name, config)
          local center = {key = key, name = name, set = 'Joker', rarity = 1,
            cost = 5, order = 1, config = config, blueprint_compat = true,
            discovered = true}
          local ability = {set = 'Joker', name = name, blueprint = false,
            eternal = false, perishable = false, rental = false, x_mult = 1,
            t_mult = 0, t_chips = 0, type = '', chips = 0, mult = 0,
            h_mult = 0, h_x_mult = 0, h_size = 0, d_size = 0,
            driver_tally = 16, invis_rounds = 0,
            loyalty_remaining = 0, hands_played_at_create = 0}
          for k, v in pairs(config) do ability[k] = v end
          if config.Xmult then ability.x_mult = config.Xmult end
          if type(config.extra) == 'table' and config.extra.suit and config.extra.s_mult then
            ability.effect = 'Suit Mult'
          end
          local joker = {config = {center = center}, ability = ability,
            debuff = false, edition = nil, area = G.jokers,
            T = {x = 0, y = 0, w = 1, h = 1}}
          function joker:juice_up() end
          return joker
        end
        """
    )
    lua.globals().G.deck.cards = lua.table_from([True] * 47)
    for hand in HANDS:
        lua.globals().G.GAME.hands[hand] = lua.table_from(
            {
                "played": 1,
                "played_this_round": 1,
                "level": 1,
                "chips": 10,
                "mult": 2,
                "visible": True,
            }
        )
    return lua


def table_to_py(value):
    if isinstance(value, dict):
        return {str(key): table_to_py(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [table_to_py(item) for item in value]
    return value


def lua_get(table, key, default=None):
    try:
        value = table[key]
    except (KeyError, TypeError):
        return default
    return default if value is None else value


def generate(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    centers = {item["id"]: item for item in content["jokers"]}
    lua = build_lua(reference)
    cases = []
    skipped = []
    for joker_id in JOKERS:
        item = centers[joker_id]
        for scenario_name, spec in SCENARIOS.items():
            lua.execute(
                "G.GAME.pseudorandom={seed='JOKERORACLE'}; "
                "G.GAME.pseudorandom.hashed_seed=pseudohash('JOKERORACLE')"
            )
            card_list = [lua.globals().make_play_card(rank, suit) for rank, suit in spec]
            for ordinal, card in enumerate(card_list):
                card["ordinal"] = ordinal
            cards = lua.table_from(card_list)
            joker = lua.globals().make_joker(
                joker_id, item["name"], lua.table_from(item.get("config") or {})
            )
            if joker_id in {
                "j_greedy_joker",
                "j_lusty_joker",
                "j_wrathful_joker",
                "j_gluttonous_joker",
            }:
                joker.ability["effect"] = "Suit Mult"
            lua.globals().G.jokers.cards = lua.table_from([joker])
            lua.globals().G.play.cards = cards
            poker_hands = lua.globals().evaluate_poker_hand(cards)
            order = [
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
            hand_name = next(name for name in order if len(poker_hands[name]) > 0)
            scoring_table = poker_hands[hand_name][1]
            scoring = [scoring_table[index] for index in range(1, len(scoring_table) + 1)]
            scoring_ordinals = {card["ordinal"] for card in scoring}
            held = [card for card in card_list if card["ordinal"] not in scoring_ordinals]
            lua.globals().G.hand.cards = lua.table_from(held)
            chips = 0
            mult = 0.0
            xmult = 1.0
            money = 0
            try:
                base_context = {
                    "cardarea": lua.globals().G.jokers,
                    "joker_main": True,
                    "full_hand": cards,
                    "scoring_hand": lua.table_from(scoring),
                    "poker_hands": poker_hands,
                    "scoring_name": hand_name,
                }
                calls = []
                if joker_id in MAIN_ONLY:
                    calls.append(lua.table_from(base_context))
                elif joker_id in SCORING_ONLY:
                    for card in scoring:
                        calls.append(
                            lua.table_from(
                                {
                                    **base_context,
                                    "cardarea": lua.globals().G.play,
                                    "joker_main": False,
                                    "individual": True,
                                    "other_card": card,
                                }
                            )
                        )
                elif joker_id in HELD_ONLY:
                    for card in held:
                        calls.append(
                            lua.table_from(
                                {
                                    **base_context,
                                    "cardarea": lua.globals().G.hand,
                                    "joker_main": False,
                                    "individual": True,
                                    "other_card": card,
                                }
                            )
                        )
                for context in calls:
                    result = lua.globals().Card.calculate_joker(joker, context)
                    if not result:
                        continue
                    chips += int(lua_get(result, "chip_mod", lua_get(result, "chips", 0)) or 0)
                    mult += float(lua_get(result, "mult_mod", lua_get(result, "mult", 0)) or 0)
                    mult += float(lua_get(result, "h_mult", 0) or 0)
                    xmult *= float(
                        lua_get(
                            result,
                            "x_mult_mod",
                            lua_get(result, "Xmult_mod", lua_get(result, "x_mult", 1)),
                        )
                        or 1
                    )
                    xmult *= float(lua_get(result, "h_x_mult", 1) or 1)
                    money += int(lua_get(result, "dollars", 0) or 0)
            except (LuaError, KeyError, TypeError, ValueError, IndexError) as error:
                skipped.append({"joker": joker_id, "scenario": scenario_name, "error": str(error)})
                continue
            cases.append(
                {
                    "joker": joker_id,
                    "scenario": scenario_name,
                    "cards": [{"id": rank, "suit": suit} for rank, suit in spec],
                    "hand": hand_name,
                    "chips": chips,
                    "mult": mult,
                    "xmult": xmult,
                    "money": money,
                }
            )
    return {"cases": cases, "skipped": skipped}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--content", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument(
        "--output", type=Path, default=Path("crates/balatro_core/data/joker_golden.json")
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    result = generate(args.reference, args.content)
    write_json(args.output, result)
    print({"cases": len(result["cases"]), "skipped": len(result["skipped"])})


if __name__ == "__main__":
    main()
