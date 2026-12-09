"""生成供 Rust 差分测试使用的 LuaJIT/Balatro 黄金向量。

需要可选依赖 lupa 和本机 Balatro 1.0.1o 源码目录或 exe。生成 JSON 已提交，
普通 Rust 测试无需安装 Lua 运行时。
"""

from __future__ import annotations

import argparse
import json
import random
import struct
from pathlib import Path

from balatro_lua_source import materialize_reference
from lupa.luajit21 import LuaRuntime
from oracle_utils import write_json


def lua_table(value):
    if isinstance(value, dict):
        return {str(key): lua_table(item) for key, item in value.items()}
    if isinstance(value, list):
        return [lua_table(item) for item in value]
    return value


def generate_rng(reference: Path) -> dict:
    lua = LuaRuntime(unpack_returned_tuples=True)
    lua.execute(
        """
        function generate_case(seed)
            math.randomseed(seed)
            local floats = {}
            local ints = {}
            for i = 1, 24 do floats[#floats + 1] = math.random() end
            math.randomseed(seed)
            for i = 1, 24 do ints[#ints + 1] = math.random(0, 1000) end
            math.randomseed(seed)
            local cards = {}
            for i = 0, 51 do cards[#cards + 1] = i end
            for i = #cards, 2, -1 do
                local j = math.random(i)
                cards[i], cards[j] = cards[j], cards[i]
            end
            return {floats = floats, ints = ints, shuffle = cards}
        end
        """
    )
    seeds = [0.0, 0.123456789, 0.5, 1.0, 3.141592653589793, 42.0, 0.999999999999]
    cases = []
    for seed in seeds:
        value = lua.globals().generate_case(seed)
        floats = [
            struct.pack(">d", float(value["floats"][index])).hex()
            for index in range(1, len(value["floats"]) + 1)
        ]
        ints = [int(value["ints"][index]) for index in range(1, len(value["ints"]) + 1)]
        shuffle = [int(value["shuffle"][index]) for index in range(1, len(value["shuffle"]) + 1)]
        cases.append(
            {
                "seed": struct.pack(">d", seed).hex(),
                "floats": floats,
                "ints": ints,
                "shuffle": shuffle,
            }
        )
    return {"cases": cases}


def generate_poker(reference: Path) -> dict:
    lua = LuaRuntime(unpack_returned_tuples=True)
    lua.execute(
        """
        G = {GAME = {pseudorandom = {seed = 'X', hashed_seed = 0}}, FUNCS = {}, C = {}}
        find_joker = function() return {} end
        localize = function(value) return value end
        """
    )
    lua.execute((reference / "functions/misc_functions.lua").read_text(encoding="utf-8"))
    lua.execute(
        """
        function make_card(id, suit)
            return {
                get_id = function() return id end,
                get_nominal = function() return id end,
                is_suit = function(_, wanted) return wanted == suit end,
            }
        end

        function evaluate_case(cards)
            local result = evaluate_poker_hand(cards)
            local order = {
                'Flush Five', 'Flush House', 'Five of a Kind', 'Straight Flush',
                'Four of a Kind', 'Full House', 'Flush', 'Straight',
                'Three of a Kind', 'Two Pair', 'Pair', 'High Card'
            }
            local name = nil
            local scoring = nil
            for _, candidate in ipairs(order) do
                if result[candidate] and #result[candidate] > 0 then
                    name = candidate
                    scoring = result[candidate][1]
                    break
                end
            end
            local indices = {}
            for index, card in ipairs(cards) do
                for _, scored in ipairs(scoring) do
                    if card == scored then indices[#indices + 1] = index - 1 end
                end
            end
            if name == 'Straight Flush' then
                local minimum = 15
                for _, card in ipairs(scoring) do minimum = math.min(minimum, card:get_id()) end
                if minimum >= 10 then name = 'Royal Flush' end
            end
            return name, indices
        end
        """
    )
    suits = ["Clubs", "Diamonds", "Hearts", "Spades"]
    deck = [(rank, suit) for suit in suits for rank in range(2, 15)]
    rng = random.Random(0xBA17A0)
    cases = []
    seen = set()
    for _ in range(6000):
        size = rng.randint(1, 5)
        cards = rng.sample(deck, size)
        cases.append(cards)
    curated = [
        [(14, "Spades"), (13, "Spades"), (12, "Spades"), (11, "Spades"), (10, "Spades")],
        [(9, "Hearts"), (9, "Hearts"), (9, "Clubs"), (9, "Diamonds"), (9, "Spades")],
        [(9, "Hearts"), (9, "Hearts"), (9, "Hearts"), (4, "Hearts"), (4, "Hearts")],
        [(14, "Clubs"), (14, "Diamonds"), (14, "Hearts"), (14, "Spades"), (14, "Clubs")],
        [(2, "Clubs"), (3, "Diamonds"), (4, "Hearts"), (5, "Spades"), (6, "Clubs")],
        [(14, "Clubs"), (2, "Diamonds"), (3, "Hearts"), (4, "Spades"), (5, "Clubs")],
        [(10, "Clubs"), (10, "Diamonds"), (9, "Hearts"), (9, "Spades"), (8, "Clubs")],
        [(9, "Hearts"), (9, "Hearts"), (9, "Hearts"), (9, "Hearts"), (2, "Clubs")],
        [(9, "Hearts"), (8, "Hearts"), (7, "Hearts"), (6, "Hearts"), (5, "Hearts")],
        [(9, "Hearts"), (9, "Hearts"), (9, "Hearts"), (9, "Hearts"), (9, "Hearts")],
    ]
    cases.extend(curated)
    output = []
    for cards in cases:
        lua_cards = lua.table_from([lua.eval("make_card")(rank, suit) for rank, suit in cards])
        name, indices = lua.globals().evaluate_case(lua_cards)
        seen.add(name)
        output.append(
            {
                "cards": [{"id": rank, "suit": suit} for rank, suit in cards],
                "hand": name,
                "scoring": [int(index) for index in indices.values()],
            }
        )
    expected = {
        "High Card",
        "Pair",
        "Two Pair",
        "Three of a Kind",
        "Straight",
        "Flush",
        "Full House",
        "Four of a Kind",
        "Straight Flush",
        "Royal Flush",
        "Five of a Kind",
        "Flush House",
        "Flush Five",
    }
    missing = expected - seen
    if missing:
        raise RuntimeError(f"golden corpus is missing hand types: {sorted(missing)}")
    return {"cases": output}


def generate_shop_rng(reference: Path, content_path: Path) -> dict:
    lua = LuaRuntime(unpack_returned_tuples=True)
    lua.execute(
        """
        G = {GAME = {pseudorandom = {}}, FUNCS = {}, C = {}}
        find_joker = function() return {} end
        localize = function(value) return value end
        """
    )
    lua.execute((reference / "functions/misc_functions.lua").read_text(encoding="utf-8"))
    lua.execute(
        """
        function set_seed(seed)
            G.GAME.pseudorandom = {seed = seed}
            G.GAME.pseudorandom.hashed_seed = pseudohash(seed)
        end
        function poll(key) return pseudorandom(key) end
        function pick(pool, key)
            local value = pseudorandom_element(pool, pseudoseed(key))
            return value
        end
        """
    )
    content = json.loads(content_path.read_text(encoding="utf-8"))

    def poll(seed: str, key: str) -> float:
        lua.globals().set_seed(seed)
        return float(lua.globals().poll(key))

    def pick(seed: str, pool: list[str], key: str) -> str:
        lua.globals().set_seed(seed)
        return str(lua.globals().pick(lua.table_from(pool), key))

    initial_gated = {
        "j_steel_joker",
        "j_stone",
        "j_lucky_cat",
        "j_ticket",
        "j_glass",
        "j_cavendish",
    }
    rarity_cases = []
    for seed, rarity in [("SHOP0000", 2), ("SHOP0001", 1), ("SHOP0006", 3)]:
        raw_pool = sorted(
            [item["id"] for item in content["jokers"] if item["rarity"] == rarity],
            key=lambda content_id: next(
                item["order"] for item in content["jokers"] if item["id"] == content_id
            ),
        )
        pool = ["UNAVAILABLE" if item in initial_gated else item for item in raw_pool]
        first = pick(seed, pool, f"Joker{rarity}sho1")
        first_attempt = 2
        while first == "UNAVAILABLE":
            first = pick(seed, pool, f"Joker{rarity}sho1_resample{first_attempt}")
            first_attempt += 1
        unavailable = pool.copy()
        unavailable[raw_pool.index(first)] = "UNAVAILABLE"
        second = pick(seed, unavailable, f"Joker{rarity}sho1")
        attempt = 2
        while second == "UNAVAILABLE":
            second = pick(seed, unavailable, f"Joker{rarity}sho1_resample{attempt}")
            attempt += 1
        rarity_cases.append(
            {
                "seed": seed,
                "rarity": rarity,
                "first": first,
                "resampled": second,
                "resample_attempt": attempt,
            }
        )

    edition_cases = []
    for expected, seed in [
        ("Negative", "ED00248"),
        ("Polychrome", "ED00033"),
        ("Holographic", "ED00015"),
        ("Foil", "ED00099"),
        ("None", "ED00000"),
    ]:
        edition_cases.append(
            {"seed": seed, "key": "edisho1", "roll": poll(seed, "edisho1"), "edition": expected}
        )

    sticker_cases = []
    for expected, seed, key in [
        ("Eternal", "ED00001", "etperpoll1"),
        ("Perishable", "ED00002", "etperpoll1"),
        ("Rental", "ED00004", "ssjr1"),
    ]:
        sticker_cases.append(
            {"seed": seed, "key": key, "roll": poll(seed, key), "sticker": expected}
        )

    category_cases = []
    for seed in ["CDT0000", "CDT0001", "CDT0002", "CDT0003", "CDT0004"]:
        roll = poll(seed, "cdt1") * 28.0
        category = "Joker" if roll <= 20.0 else "Tarot" if roll <= 24.0 else "Planet"
        category_cases.append({"seed": seed, "roll": roll, "category": category})

    booster_cases = []
    boosters = content["booster_packs"]
    total_weight = sum(float(item["weight"]) for item in boosters)
    for seed in ["PACK0000", "PACK0001", "PACK0002", "PACK0003", "PACK0004"]:
        roll = poll(seed, "shop_pack1") * total_weight
        cumulative = 0.0
        selected = boosters[-1]["id"]
        for booster in boosters:
            cumulative += float(booster["weight"])
            if roll <= cumulative:
                selected = booster["id"]
                break
        booster_cases.append({"seed": seed, "roll": roll, "booster": selected})
    return {
        "rarity": rarity_cases,
        "editions": edition_cases,
        "stickers": sticker_cases,
        "categories": category_cases,
        "boosters": booster_cases,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--output",
        type=Path,
        default=Path("crates/balatro_core/data"),
    )
    args = parser.parse_args()
    reference = materialize_reference(args.reference)
    args.output.mkdir(parents=True, exist_ok=True)
    write_json(args.output / "rng_golden.json", generate_rng(reference))
    write_json(args.output / "poker_golden.json", generate_poker(reference))
    write_json(
        args.output / "shop_rng_golden.json",
        generate_shop_rng(reference, args.output / "content.json"),
    )


if __name__ == "__main__":
    main()
