"""从官方 blind.lua 生成无界面 Boss 行为黄金向量。"""

from __future__ import annotations

import argparse
from pathlib import Path

from balatro_lua_source import materialize_reference
from lupa.luajit21 import LuaRuntime
from oracle_utils import write_json

BOSS_IDS = [
    "bl_ox",
    "bl_hook",
    "bl_mouth",
    "bl_fish",
    "bl_club",
    "bl_manacle",
    "bl_tooth",
    "bl_wall",
    "bl_house",
    "bl_mark",
    "bl_final_bell",
    "bl_wheel",
    "bl_arm",
    "bl_psychic",
    "bl_goad",
    "bl_water",
    "bl_eye",
    "bl_plant",
    "bl_needle",
    "bl_head",
    "bl_final_leaf",
    "bl_final_vessel",
    "bl_window",
    "bl_serpent",
    "bl_pillar",
    "bl_flint",
    "bl_final_acorn",
    "bl_final_heart",
]

NAMES = {
    "bl_ox": "The Ox",
    "bl_hook": "The Hook",
    "bl_mouth": "The Mouth",
    "bl_fish": "The Fish",
    "bl_club": "The Club",
    "bl_manacle": "The Manacle",
    "bl_tooth": "The Tooth",
    "bl_wall": "The Wall",
    "bl_house": "The House",
    "bl_mark": "The Mark",
    "bl_final_bell": "Cerulean Bell",
    "bl_wheel": "The Wheel",
    "bl_arm": "The Arm",
    "bl_psychic": "The Psychic",
    "bl_goad": "The Goad",
    "bl_water": "The Water",
    "bl_eye": "The Eye",
    "bl_plant": "The Plant",
    "bl_needle": "The Needle",
    "bl_head": "The Head",
    "bl_final_leaf": "Verdant Leaf",
    "bl_final_vessel": "Violet Vessel",
    "bl_window": "The Window",
    "bl_serpent": "The Serpent",
    "bl_pillar": "The Pillar",
    "bl_flint": "The Flint",
    "bl_final_acorn": "Amber Acorn",
    "bl_final_heart": "Crimson Heart",
}

DEBUFFS = {
    "bl_club": {"suit": "Clubs"},
    "bl_goad": {"suit": "Spades"},
    "bl_window": {"suit": "Diamonds"},
    "bl_head": {"suit": "Hearts"},
    "bl_plant": {"is_face": "face"},
    "bl_psychic": {"h_size_ge": 5},
}


def build_lua(reference: Path) -> LuaRuntime:
    lua = LuaRuntime(unpack_returned_tuples=True)
    lua.execute(
        """
        G = {
          GAME = {hands = {}, dollars = 10, probabilities = {normal = 1},
            round_resets = {ante = 1}, current_round = {hands_played = 0,
            discards_used = 0, most_played_poker_hand = 'Pair'},
            modifiers = {}, pseudorandom = {}},
          FUNCS = {}, C = {}, I = {CARD = {}}, jokers = {cards = {}},
          play = {cards = {}}, hand = {cards = {}, highlighted = {}},
          E_MANAGER = {}, SETTINGS = {}
        }
        Moveable = {extend = function() return {} end}
        copy_table = function(value) return value end
        localize = function(value) return value end
        check_for_unlock = function() end
        delay = function() end
        play_sound = function() end
        ease_dollars = function(amount) G.GAME.dollars = G.GAME.dollars + amount end
        Event = function(event) return event end
        G.E_MANAGER.add_event = function(self, event) if event.func then event.func() end end
        """
    )
    lua.execute((reference / "functions/misc_functions.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "blind.lua").read_text(encoding="utf-8"))
    lua.execute(
        "play_sound = function() end; ease_dollars = function(amount) G.GAME.dollars = G.GAME.dollars + amount end"
    )
    lua.execute(
        """
        function make_card(suit, face, ordinal, played_this_ante)
          local card = {area = G.hand, base = {suit = suit, id = face and 13 or 2},
            ability = {played_this_ante = played_this_ante or false}, debuff = false,
            ordinal = ordinal or 0}
          function card:is_suit(wanted) return self.base.suit == wanted end
          function card:is_face() return self.base.id >= 11 and self.base.id <= 13 end
          function card:set_debuff(value) self.debuff = value end
          function card:juice_up() end
          return card
        end
        function make_joker(ordinal)
          local joker = {area = G.jokers, debuff = false, ordinal = ordinal or 0}
          function joker:set_debuff(value) self.debuff = value end
          function joker:juice_up() end
          return joker
        end
        function make_blind(name, debuff)
          local blind = {name = name, debuff = debuff or {}, boss = true,
            disabled = false, triggered = false, prepped = false,
            config = {blind = {}}, chips = 100, hands = {}, only_hand = nil,
            children = {animatedSprite = {}}}
          function blind:wiggle() end
          function blind:juice_up() end
          return blind
        end
        function G.hand:add_to_highlighted(card)
          self.highlighted[#self.highlighted + 1] = card
        end
        function G.hand:unhighlight_all()
          self.highlighted = {}
        end
        G.FUNCS.discard_cards_from_highlighted = function()
          G.last_discarded = G.hand.highlighted
          G.hand.highlighted = {}
        end
        function level_up_hand(_, hand, _, amount)
          G.GAME.hands[hand].level = math.max(1, G.GAME.hands[hand].level + (amount or 1))
        end
        """
    )
    for hand in [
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
    ]:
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


def generate(reference: Path) -> dict:
    lua = build_lua(reference)
    cases = []
    card_specs = [
        ("Clubs", False, False),
        ("Diamonds", False, False),
        ("Hearts", False, False),
        ("Spades", False, False),
        ("Clubs", True, False),
        ("Spades", True, True),
    ]
    for boss_id in BOSS_IDS:
        for suit, face, played in card_specs:
            card = lua.globals().make_card(suit, face, 1, played)
            blind = lua.globals().make_blind(
                NAMES[boss_id], lua.table_from(DEBUFFS.get(boss_id, {}))
            )
            lua.globals().Blind.debuff_card(blind, card)
            cases.append(
                {
                    "kind": "card_debuff",
                    "boss": boss_id,
                    "suit": suit,
                    "face": face,
                    "played_this_ante": played,
                    "expected": bool(card.debuff),
                }
            )

    for mult, chips in [(7, 101), (8, 100), (1, 1)]:
        blind = lua.globals().make_blind("The Flint", lua.table_from({}))
        out_mult, out_chips, changed = lua.globals().Blind.modify_hand(
            blind, lua.table_from({}), lua.table_from({}), "Pair", mult, chips
        )
        cases.append(
            {
                "kind": "modify_hand",
                "boss": "bl_flint",
                "mult": mult,
                "chips": chips,
                "expected_mult": out_mult,
                "expected_chips": out_chips,
                "changed": bool(changed),
            }
        )

    hand_cases = [
        ("bl_psychic", 4, "Pair", False, False, 1),
        ("bl_psychic", 5, "Pair", False, False, 1),
        ("bl_eye", 5, "Pair", True, False, 1),
        ("bl_eye", 5, "Flush", False, False, 1),
        ("bl_mouth", 5, "Pair", False, True, 1),
        ("bl_mouth", 5, "Flush", False, True, 1),
        ("bl_arm", 5, "Pair", False, False, 2),
        ("bl_arm", 5, "Pair", False, False, 1),
        ("bl_ox", 5, "Pair", False, False, 1),
        ("bl_ox", 5, "Flush", False, False, 1),
    ]
    for boss_id, count, hand_name, repeated, mouth_only, level in hand_cases:
        blind = lua.globals().make_blind(NAMES[boss_id], lua.table_from(DEBUFFS.get(boss_id, {})))
        blind.hands = (
            lua.table_from({"Pair": repeated}) if boss_id == "bl_eye" else lua.table_from({})
        )
        blind.only_hand = "Pair" if mouth_only else None
        lua.globals().G.GAME.hands[hand_name]["level"] = level
        cards = lua.table_from(
            [lua.globals().make_card("Spades", False, index + 1, False) for index in range(count)]
        )
        poker_hands = lua.table_from({hand_name: lua.table_from({True})})
        blocked = lua.globals().Blind.debuff_hand(blind, cards, poker_hands, hand_name, False)
        cases.append(
            {
                "kind": "debuff_hand",
                "boss": boss_id,
                "card_count": count,
                "hand": hand_name,
                "repeated": repeated,
                "mouth_only": mouth_only,
                "level": level,
                "expected": bool(blocked),
                "triggered": bool(blind.triggered),
            }
        )

    lua.execute(
        "G.GAME.pseudorandom={seed='BOSSORACLE'}; G.GAME.pseudorandom.hashed_seed=pseudohash('BOSSORACLE')"
    )
    wheel = lua.globals().make_blind("The Wheel", lua.table_from({}))
    wheel_results = []
    for index in range(12):
        card = lua.globals().make_card("Spades", False, index + 1, False)
        wheel_results.append(
            bool(lua.globals().Blind.stay_flipped(wheel, lua.globals().G.hand, card))
        )
    cases.append({"kind": "stay_flipped", "boss": "bl_wheel", "expected": wheel_results})

    for boss_id, face, prepped, hands_played, discards_used in [
        ("bl_house", False, False, 0, 0),
        ("bl_house", False, False, 1, 0),
        ("bl_mark", True, False, 0, 0),
        ("bl_mark", False, False, 0, 0),
        ("bl_fish", False, True, 0, 0),
    ]:
        blind = lua.globals().make_blind(NAMES[boss_id], lua.table_from({}))
        blind.prepped = prepped
        lua.globals().G.GAME.current_round.hands_played = hands_played
        lua.globals().G.GAME.current_round.discards_used = discards_used
        card = lua.globals().make_card("Spades", face, 1, False)
        result = lua.globals().Blind.stay_flipped(blind, lua.globals().G.hand, card)
        cases.append(
            {
                "kind": "stay_flipped",
                "boss": boss_id,
                "face": face,
                "prepped": prepped,
                "hands_played": hands_played,
                "discards_used": discards_used,
                "expected": bool(result),
            }
        )

    lua.execute(
        "G.GAME.pseudorandom={seed='BOSSORACLE'}; G.GAME.pseudorandom.hashed_seed=pseudohash('BOSSORACLE')"
    )
    bell_cards = [lua.globals().make_card("Spades", False, index + 1, False) for index in range(8)]
    lua.globals().G.hand.cards = lua.table_from(bell_cards)
    bell = lua.globals().make_blind("Cerulean Bell", lua.table_from({}))
    lua.globals().Blind.drawn_to_hand(bell)
    forced = next(index for index, card in enumerate(bell_cards) if card.ability.forced_selection)
    cases.append({"kind": "drawn_to_hand", "boss": "bl_final_bell", "expected_index": forced})

    lua.execute(
        "G.GAME.pseudorandom={seed='BOSSORACLE'}; G.GAME.pseudorandom.hashed_seed=pseudohash('BOSSORACLE')"
    )
    heart_jokers = [lua.globals().make_joker(index + 1) for index in range(5)]
    lua.globals().G.jokers.cards = lua.table_from(heart_jokers)
    heart = lua.globals().make_blind("Crimson Heart", lua.table_from({}))
    heart.prepped = True
    lua.globals().Blind.drawn_to_hand(heart)
    heart_index = next(index for index, joker in enumerate(heart_jokers) if joker.debuff)
    cases.append({"kind": "drawn_to_hand", "boss": "bl_final_heart", "expected_index": heart_index})

    lua.globals().G.GAME.dollars = 10
    tooth = lua.globals().make_blind("The Tooth", lua.table_from({}))
    lua.globals().G.play.cards = lua.table_from(
        [lua.globals().make_card("Spades", False, index + 1, False) for index in range(3)]
    )
    lua.globals().Blind.press_play(tooth)
    cases.append(
        {
            "kind": "press_play",
            "boss": "bl_tooth",
            "expected_money": lua.globals().G.GAME.dollars,
            "triggered": bool(tooth.triggered),
        }
    )

    lua.execute(
        "G.GAME.pseudorandom={seed='BOSSORACLE'}; G.GAME.pseudorandom.hashed_seed=pseudohash('BOSSORACLE')"
    )
    hook_cards = [lua.globals().make_card("Spades", False, index + 1, False) for index in range(8)]
    lua.globals().G.hand.cards = lua.table_from(hook_cards)
    lua.globals().G.hand.highlighted = lua.table_from({})
    hook = lua.globals().make_blind("The Hook", lua.table_from({}))
    lua.globals().Blind.press_play(hook)
    last_discarded = lua.globals().G.last_discarded
    discarded = [last_discarded[index].ordinal - 1 for index in range(1, len(last_discarded) + 1)]
    cases.append(
        {
            "kind": "press_play",
            "boss": "bl_hook",
            "expected_indices": discarded,
            "triggered": bool(hook.triggered),
        }
    )
    return {"cases": cases}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--output", type=Path, default=Path("crates/balatro_core/data/boss_golden.json")
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    result = generate(args.reference)
    write_json(args.output, result)
    print({"cases": len(result["cases"])})


if __name__ == "__main__":
    main()
