"""从官方 Lua 生成无界面 Deck 初始化黄金向量。"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from balatro_lua_source import materialize_reference
from lua_consumable_oracle import make_play_card
from lua_voucher_oracle import reset_voucher_game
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
    lua = build_card_lua(reference, content)
    lua.execute("Object = {extend = function() return {} end}")
    lua.execute((reference / "back.lua").read_text(encoding="utf-8"))
    lua.execute(
        """
        OfficialBack = Back
        MockCardConstructor = Card
        Card = setmetatable({apply_to_run = OfficialCard.apply_to_run}, {
          __call = function(_, ...) return MockCardConstructor(...) end
        })
        function make_back(key)
          local center = G.P_CENTERS[key]
          local back = {name = center.name, effect = {config = center.config}}
          back.apply_to_run = OfficialBack.apply_to_run
          return back
        end
        """
    )
    return lua


def build_card_lua(reference: Path, content: dict) -> LuaRuntime:
    from lua_consumable_oracle import build_lua as build_consumable_lua

    return build_consumable_lua(reference, content)


def reset_deck_game(lua: LuaRuntime, seed: str) -> None:
    reset_voucher_game(lua, seed)
    lua.execute(
        """
        G.GAME.starting_params = {
          hands = 4, discards = 3, dollars = 4, reroll_cost = 5,
          joker_slots = 5, hand_size = 8, consumable_slots = 2,
          ante_scaling = 1, no_faces = false, erratic_suits_and_ranks = false
        }
        G.GAME.modifiers = {}
        G.GAME.used_vouchers = {}
        G.GAME.starting_voucher_count = 0
        G.GAME.spectral_rate = 0
        G.playing_cards = {}
        """
    )
    suits = ["Spades", "Hearts", "Clubs", "Diamonds"]
    serial = 0
    for suit in suits:
        for rank in range(2, 15):
            card = make_play_card(lua, rank, suit, x=serial)
            lua.globals().table.insert(lua.globals().G.playing_cards, card)
            serial += 1


def snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    params = game.starting_params
    modifiers = game.modifiers
    cards = lua.globals().G.playing_cards
    consumables = lua.globals().G.consumeables.cards
    suit_counts = {name: 0 for name in ["Spades", "Hearts", "Clubs", "Diamonds"]}
    for index in range(1, len(cards) + 1):
        suit_counts[str(cards[index].base.suit)] += 1
    return {
        "hands": int(params.hands),
        "discards": int(params.discards),
        "dollars": int(params.dollars),
        "reroll_cost": int(params.reroll_cost),
        "joker_slots": int(params.joker_slots) + int(lua.globals().G.jokers.config.card_limit) - 5,
        "hand_size": int(params.hand_size) + int(lua.globals().G.hand.config.card_limit) - 8,
        "consumable_slots": int(params.consumable_slots)
        + int(lua.globals().G.consumeables.config.card_limit)
        - 2,
        "ante_scaling": float(params.ante_scaling),
        "no_faces": bool(params.no_faces),
        "erratic": bool(params.erratic_suits_and_ranks),
        "no_interest": bool(modifiers.no_interest),
        "money_per_hand": int(modifiers.money_per_hand or 0),
        "money_per_discard": int(modifiers.money_per_discard or 0),
        "spectral_rate": float(game.spectral_rate),
        "starting_voucher_count": int(game.starting_voucher_count),
        "used_vouchers": sorted(game.used_vouchers.keys()),
        "consumables": [
            str(consumables[index].config.center.key) for index in range(1, len(consumables) + 1)
        ],
        "suit_counts": suit_counts,
    }


def generate(reference: Path, content_path: Path) -> dict:
    full_content = json.loads(content_path.read_text(encoding="utf-8"))
    lua = build_lua(reference, full_content)
    for item in full_content["decks"]:
        config = dict(item.get("config") or {})
        center = lua.table_from(
            {
                "key": item["id"],
                "name": item["name"],
                "set": "Back",
            }
        )
        center.config = to_lua(lua, config)
        lua.globals().G.P_CENTERS[item["id"]] = center
    cases = []
    for item in full_content["decks"]:
        key = item["id"]
        reset_deck_game(lua, f"DECK:{key}")
        back = lua.globals().make_back(key)
        back.apply_to_run(back)
        if bool(lua.globals().G.GAME.starting_params.erratic_suits_and_ranks):
            lua.execute(
                """
                local selected = {}
                for index = 1, 52 do
                  selected[index] = pseudorandom_element(G.P_CARDS, pseudoseed('erratic'))
                end
                table.sort(selected, function(a, b) return a.key < b.key end)
                G.playing_cards = {}
                for index, front in ipairs(selected) do
                  local card = Card(0, 0, 1, 1, front, G.P_CENTERS.c_base, {playing_card = index})
                  card.playing_card = index
                  table.insert(G.playing_cards, card)
                end
                """
            )
        if bool(lua.globals().G.GAME.starting_params.no_faces):
            filtered = lua.table()
            cards = lua.globals().G.playing_cards
            for index in range(1, len(cards) + 1):
                card = cards[index]
                if int(card.base.id) < 11 or int(card.base.id) == 14:
                    lua.globals().table.insert(filtered, card)
            lua.globals().G.playing_cards = filtered
        cases.append({"id": key, "name": item["name"], "after": snapshot(lua)})
    return {"cases": cases}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--content", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument(
        "--output", type=Path, default=Path("crates/balatro_core/data/deck_golden.json")
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    result = generate(args.reference, args.content)
    write_json(args.output, result)
    print({"cases": len(result["cases"])})


if __name__ == "__main__":
    main()
