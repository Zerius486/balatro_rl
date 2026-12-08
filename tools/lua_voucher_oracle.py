"""从官方 Lua 生成无界面 Voucher 效果黄金向量。"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from balatro_lua_source import materialize_reference
from lua_consumable_oracle import build_lua, reset_game
from lupa.luajit21 import LuaRuntime
from oracle_utils import write_json


def reset_voucher_game(lua: LuaRuntime, seed: str) -> None:
    reset_game(lua, seed)
    lua.execute(
        """
        G.GAME.shop = {joker_max = 2}
        G.GAME.round_resets.reroll_cost = 5
        G.GAME.current_round.reroll_cost = 5
        G.GAME.round_resets.hands = 4
        G.GAME.current_round.hands_left = 4
        G.GAME.round_resets.discards = 3
        G.GAME.current_round.discards_left = 3
        G.GAME.round_resets.ante = 1
        G.GAME.round_resets.blind_ante = 1
        G.GAME.tarot_rate = 4
        G.GAME.planet_rate = 4
        G.GAME.edition_rate = 1
        G.GAME.playing_card_rate = 0
        G.GAME.discount_percent = 0
        G.GAME.interest_cap = 5
        G.I = G.I or {}
        G.I.CARD = {}
        change_shop_size = function(delta) G.GAME.shop.joker_max = G.GAME.shop.joker_max + delta end
        ease_hands_played = function(delta)
          G.GAME.current_round.hands_left = G.GAME.current_round.hands_left + delta
        end
        ease_discard = function(delta)
          G.GAME.current_round.discards_left = G.GAME.current_round.discards_left + delta
        end
        ease_ante = function(delta) G.GAME.round_resets.ante = G.GAME.round_resets.ante + delta end
        """
    )


def make_voucher(lua: LuaRuntime, key: str):
    center = lua.globals().G.P_CENTERS[key]
    card = lua.globals().Card(0, 0, 1, 1, lua.globals().G.P_CARDS["S_A"], center, {})
    card.ability.set = "Voucher"
    card.ability.name = center.name
    card.ability.consumeable = False
    card.ability.extra = center.config.extra
    card.apply_to_run = lua.globals().OfficialCard.apply_to_run
    return card


def snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    return {
        "shop_slots": int(game.shop.joker_max),
        "tarot_rate": float(game.tarot_rate),
        "planet_rate": float(game.planet_rate),
        "edition_rate": float(game.edition_rate),
        "playing_card_rate": float(game.playing_card_rate),
        "consumable_slots": int(lua.globals().G.consumeables.config.card_limit),
        "discount_percent": int(game.discount_percent),
        "reroll_base": int(game.round_resets.reroll_cost),
        "reroll_current": int(game.current_round.reroll_cost),
        "interest_cap": int(game.interest_cap),
        "base_hands": int(game.round_resets.hands),
        "hands_left": int(game.current_round.hands_left),
        "base_discards": int(game.round_resets.discards),
        "discards_left": int(game.current_round.discards_left),
        "hand_size": int(lua.globals().G.hand.config.card_limit),
        "joker_slots": int(lua.globals().G.jokers.config.card_limit),
        "ante": int(game.round_resets.ante),
        "blind_ante": int(game.round_resets.blind_ante),
    }


def generate(reference: Path, content_path: Path) -> dict:
    full_content = json.loads(content_path.read_text(encoding="utf-8"))
    lua = build_lua(reference, full_content)
    cases = []
    for item in full_content["vouchers"]:
        key = item["id"]
        reset_voucher_game(lua, f"VOUCHER:{key}")
        voucher = make_voucher(lua, key)
        voucher.apply_to_run(voucher)
        cases.append({"id": key, "name": item["name"], "after": snapshot(lua)})
    return {"cases": cases}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--content", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument(
        "--output", type=Path, default=Path("crates/balatro_core/data/voucher_golden.json")
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    result = generate(args.reference, args.content)
    write_json(args.output, result)
    print({"cases": len(result["cases"])})


if __name__ == "__main__":
    main()
