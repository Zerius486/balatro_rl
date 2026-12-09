"""从官方 Lua 生成无界面 Tag 效果黄金向量。"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from balatro_lua_source import materialize_reference
from lua_consumable_oracle import build_lua as build_consumable_lua
from lua_joker_oracle import HANDS
from lupa.luajit21 import LuaRuntime
from oracle_utils import write_json


def to_lua(lua: LuaRuntime, value):
    if isinstance(value, dict):
        table = lua.table()
        numeric = bool(value) and all(str(key).isdigit() for key in value)
        for key, item in value.items():
            table[int(key) if numeric else key] = to_lua(lua, item)
        return table
    if isinstance(value, list):
        table = lua.table()
        for index, item in enumerate(value, 1):
            table[index] = to_lua(lua, item)
        return table
    return value


def build_lua(reference: Path, content: dict) -> LuaRuntime:
    lua = build_consumable_lua(reference, content)
    lua.execute("Object = {extend = function() return {} end}")
    lua.execute((reference / "tag.lua").read_text(encoding="utf-8"))
    lua.execute(
        """
        OfficialTag = Tag
        G.P_TAGS = {}
        G.P_CARDS.empty = {key = 'empty', value = '', suit = '', id = 0}
        function make_tag(key)
          local proto = G.P_TAGS[key]
          local tag = {
            key = key, config = proto.config, name = proto.name, pos = proto.pos,
            triggered = false, ID = 1, ability = {orbital_hand = 'Pair'}
          }
          tag.apply_to_run = OfficialTag.apply_to_run
          tag.yep = function(self, message, colour, func) if func then func() end end
          tag.nope = function() end
          tag.remove = function() end
          tag.juice_up = function() end
          return tag
        end
        Tag = function(key) return make_tag(key) end
        """
    )
    return lua


def reset_tag_game(lua: LuaRuntime, seed: str) -> None:
    lua.execute(
        """
        G.GAME = {
          dollars = 10, skips = 2, hands_played = 3, unused_discards = 4,
          last_blind = {boss = true}, round_resets = {ante = 1, hands = 4, discards = 3,
            reroll_cost = 5, temp_handsize = 0},
          current_round = {hands_left = 4, discards_left = 3, reroll_cost = 5},
          shop = {joker_max = 2}, shop_d6ed = false, shop_free = false,
          tags = {}, pseudorandom = {}, hands = {}, used_jokers = {}, used_vouchers = {},
          banned_keys = {}, pool_flags = {}, edition_rate = 1,
          modifiers = {enable_eternals_in_shop = true, enable_perishables_in_shop = true, enable_rentals_in_shop = true},
          selected_back = {pos = {}}
        }
        G.hand = make_area(8)
        G.jokers = make_area(5)
        G.consumeables = make_area(2)
        G.deck = make_area(52)
        G.play = make_area(5)
        G.shop_jokers = make_area(2)
        G.shop_booster = make_area(2)
        G.shop_vouchers = make_area(1)
        G.playing_cards = {}
        G.ARGS = {}
        G.shop = {}
        G.CONTROLLER = {locks = {}}
        G.C = {SECONDARY_SET = {Planet = 'Planet', Spectral = 'Spectral', Voucher = 'Voucher'}}
        G.FUNCS = {
          use_card = function(args) G.used_pack = args.config.ref_table.config.center.key end,
          reroll_boss = function()
            G.boss_rerolls = (G.boss_rerolls or 0) + 1
            G.from_boss_tag = true
          end
        }
        G.used_pack = nil
        G.boss_rerolls = 0
        G.from_boss_tag = false
        G.SETTINGS = {GAMESPEED = 1}
        calculate_reroll_cost = function()
          G.GAME.current_round.reroll_cost = G.GAME.round_resets.temp_reroll_cost or G.GAME.round_resets.reroll_cost
        end
        create_shop_card_ui = function() end
        get_next_voucher_key = function() return 'v_overstock_norm' end
        add_tag = function(tag) table.insert(G.GAME.tags, tag.key) end
        """
    )
    for hand in HANDS:
        lua.globals().G.GAME.hands[hand] = lua.table_from(
            {
                "level": 1,
                "chips": 10,
                "mult": 2,
                "s_chips": 10,
                "l_chips": 10,
                "s_mult": 2,
                "l_mult": 1,
                "played": 1,
                "played_this_round": 0,
                "visible": hand not in {"Flush Five", "Flush House", "Five of a Kind"},
            }
        )
    lua.execute(
        "function set_seed(seed) G.GAME.pseudorandom={seed=seed}; "
        "G.GAME.pseudorandom.hashed_seed=pseudohash(seed) end"
    )
    lua.globals().set_seed(seed)


def make_shop_joker(lua: LuaRuntime, key: str = "j_jolly"):
    center = lua.globals().G.P_CENTERS[key]
    card = lua.globals().Card(0, 0, 1, 1, lua.globals().G.P_CARDS.empty, center, {})
    card.ability.set = "Joker"
    card.ability.name = center.name
    card.ability.consumeable = False
    lua.globals().G.shop_jokers.emplace(lua.globals().G.shop_jokers, card)
    return card


def make_shop_booster(lua: LuaRuntime, key: str = "booster_arcana_normal"):
    center = lua.globals().G.P_CENTERS[key]
    card = lua.globals().Card(0, 0, 1, 1, lua.globals().G.P_CARDS.empty, center, {})
    card.ability.set = "Booster"
    card.ability.name = center.name
    card.ability.consumeable = False
    lua.globals().G.shop_booster.emplace(lua.globals().G.shop_booster, card)
    return card


def snapshot(lua: LuaRuntime, result_dollars: int = 0) -> dict:
    game = lua.globals().G.GAME

    def card_info(card):
        return {
            "key": str(card.config.center.key),
            "edition": (
                {
                    "negative": "Negative",
                    "polychrome": "Polychrome",
                    "holo": "Holographic",
                    "foil": "Foil",
                }.get(
                    next(
                        (name for name, flag in card.edition.items() if flag),
                        "None",
                    ),
                    "None",
                )
                if card.edition
                else "None"
            ),
            "rarity": int(card.config.center.rarity or 0),
            "couponed": bool(card.ability.couponed),
        }

    shop_jokers = lua.globals().G.shop_jokers.cards
    shop_booster = lua.globals().G.shop_booster.cards
    shop_vouchers = lua.globals().G.shop_vouchers.cards
    jokers = lua.globals().G.jokers.cards
    return {
        "money": int(game.dollars),
        "hand_size": int(lua.globals().G.hand.config.card_limit),
        "temp_handsize": int(game.round_resets.temp_handsize or 0),
        "reroll_current": int(game.current_round.reroll_cost),
        "levels": {hand: int(game.hands[hand].level) for hand in HANDS},
        "jokers": [card_info(jokers[index]) for index in range(1, len(jokers) + 1)],
        "shop_jokers": [card_info(shop_jokers[index]) for index in range(1, len(shop_jokers) + 1)],
        "shop_booster": [
            card_info(shop_booster[index]) for index in range(1, len(shop_booster) + 1)
        ],
        "shop_vouchers": [
            str(shop_vouchers[index].config.center.key)
            for index in range(1, len(shop_vouchers) + 1)
        ],
        "used_pack": lua.globals().G.used_pack,
        "boss_rerolls": int(lua.globals().G.boss_rerolls),
        "from_boss_tag": bool(lua.globals().G.from_boss_tag),
        "tags": [str(key) for key in game.tags.values()] if game.tags else [],
        "result_dollars": result_dollars,
    }


def generate(reference: Path, content_path: Path) -> dict:
    full_content = json.loads(content_path.read_text(encoding="utf-8"))
    lua = build_lua(reference, full_content)
    for item in full_content["tags"]:
        center = lua.table_from(
            {
                "key": item["id"],
                "name": item["name"],
                "set": "Tag",
                "pos": lua.table_from({"x": 0, "y": 0}),
            }
        )
        center.config = to_lua(lua, item.get("config") or {})
        lua.globals().G.P_TAGS[item["id"]] = center
    aliases = {
        "p_arcana_mega_1": "booster_arcana_mega",
        "p_arcana_mega_2": "booster_arcana_mega",
        "p_celestial_mega_1": "booster_celestial_mega",
        "p_celestial_mega_2": "booster_celestial_mega",
        "p_spectral_normal_1": "booster_spectral_normal",
        "p_standard_mega_1": "booster_standard_mega",
        "p_buffoon_mega_1": "booster_buffoon_mega",
    }
    for alias, target in aliases.items():
        source = lua.globals().G.P_CENTERS[target]
        center = lua.table_from(
            {
                "key": alias,
                "name": source.name,
                "set": "Booster",
                "rarity": 0,
                "cost": 0,
                "order": source.order,
                "config": source.config,
            }
        )
        lua.globals().G.P_CENTERS[alias] = center
    cases = []
    for item in full_content["tags"]:
        key = item["id"]
        reset_tag_game(lua, f"TAG:{key}")
        tag = lua.globals().make_tag(key)
        if key == "tag_orbital":
            lua.execute(
                """
                function choose_orbital_hand()
                  local hands = {'High Card','Pair','Two Pair','Three of a Kind','Straight','Flush','Full House','Four of a Kind','Straight Flush'}
                  return pseudorandom_element(hands, pseudoseed('orbital'))
                end
                """
            )
            tag.ability.orbital_hand = lua.globals().choose_orbital_hand()[0]
        context = lua.table_from({"type": item["config"]["type"]})
        result_dollars = 0
        if item["config"]["type"] == "eval":
            context.tag = tag
        elif item["config"]["type"] == "tag_add":
            context.tag = lua.globals().make_tag("tag_handy")
        elif item["config"]["type"] == "store_joker_create":
            context.area = lua.globals().G.shop_jokers
        elif item["config"]["type"] == "store_joker_modify":
            context.card = make_shop_joker(lua)
        elif key == "tag_coupon":
            make_shop_joker(lua)
            make_shop_booster(lua)
        result = tag.apply_to_run(tag, context)
        if (
            item["config"]["type"] == "store_joker_create"
            and result is not None
            and not isinstance(result, bool)
        ):
            lua.globals().G.shop_jokers.emplace(lua.globals().G.shop_jokers, result)
        if result and not isinstance(result, bool):
            try:
                result_dollars = int(result.dollars or 0)
            except (AttributeError, TypeError):
                result_dollars = 0
        cases.append({"id": key, "name": item["name"], "after": snapshot(lua, result_dollars)})
    return {"cases": cases}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--content", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument(
        "--output", type=Path, default=Path("crates/balatro_core/data/tag_golden.json")
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    result = generate(args.reference, args.content)
    write_json(args.output, result)
    print({"cases": len(result["cases"])})


if __name__ == "__main__":
    main()
