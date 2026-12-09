"""生成 Balatro create_card 无界面黄金向量。

加载官方 common_events.lua，用 mock Card/G 记录 Joker 和消耗品创建结果。
Rust 测试只读取已提交 JSON，无需 Lupa。
"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

from balatro_lua_source import materialize_reference
from lupa.luajit21 import LuaRuntime
from oracle_utils import edition_name, write_json


def build_lua(reference: Path, content: dict) -> LuaRuntime:
    lua = LuaRuntime(unpack_returned_tuples=True)
    lua.execute(
        """
        G = {
          GAME = {}, P_CENTERS = {}, P_JOKER_RARITY_POOLS = {},
          P_CENTER_POOLS = {}, P_CARDS = {}, playing_cards = {}, ARGS = {TEMP_POOL = {}},
          SETTINGS = {}, C = {}, I = {CARD = {}}
        }
        EMPTY = function() return {} end
        find_joker = function() return {} end
        delay = function() end
        localize = function(value) return value end
        """
    )
    lua.execute((reference / "functions/misc_functions.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "functions/common_events.lua").read_text(encoding="utf-8"))
    lua.execute(
        """
        local _real_find_joker = find_joker
        SHOWMAN = false
        find_joker = function(name, non_debuff)
          if name == 'Showman' and SHOWMAN then return {1} end
          return _real_find_joker(name, non_debuff)
        end
        check_for_unlock = function() end
        function Card(x, y, w, h, front, center, args)
          local card = {
            config = {center = center},
            ability = {
              set = center.set,
              name = center.name,
              consumeable = (center.set == 'Tarot' or center.set == 'Planet' or center.set == 'Spectral') and center.config or false
            },
            front = front, seal = nil,
            edition = nil, eternal = false, perishable = false, rental = false
          }
          if not G.OVERLAY_MENU and G.GAME and G.GAME.used_jokers then
            G.GAME.used_jokers[center.key] = true
          end
          for key, value in pairs(center.config or {}) do card.ability[key] = value end
          function card:set_edition(edition) self.edition = edition end
          function card:set_eternal(value)
            if self.config.center.eternal_compat ~= false then self.eternal = value end
          end
          function card:set_perishable(value)
            if self.config.center.perishable_compat ~= false then self.perishable = value end
          end
          function card:set_rental(value) self.rental = value end
          function card:set_seal(value) self.seal = value end
          function card:start_materialize() end
          return card
        end
        """
    )
    items = (
        content["jokers"] + content["consumables"] + content["vouchers"] + content["booster_packs"]
    )
    for item in items:
        config = dict(item.get("config") or {})
        config.setdefault("softlock", False)
        center = lua.table_from(
            {
                "key": item["id"],
                "name": item["name"],
                "set": item.get("set", "Booster"),
                "consumeable": item.get("set") in {"Tarot", "Planet", "Spectral"},
                "rarity": item.get("rarity") or 0,
                "cost": item.get("cost") or 0,
                "order": item.get("order") or 0,
                "weight": item.get("weight") or 1,
                "unlocked": True,
            }
        )
        center.config = lua.table_from(config)
        raw = item.get("raw") or ""
        for field in ("enhancement_gate", "yes_pool_flag", "no_pool_flag"):
            match = re.search(rf"{field}\s*=\s*['\"]([^'\"]+)['\"]", raw)
            if match:
                center[field] = match.group(1)
        for field in ("eternal_compat", "perishable_compat", "blueprint_compat"):
            match = re.search(rf"{field}\s*=\s*(true|false)", raw)
            if match:
                center[field] = match.group(1) == "true"
        lua.globals().G.P_CENTERS[item["id"]] = center
    base = lua.table_from(
        {
            "key": "c_base",
            "name": "Default Base",
            "set": "Default",
            "rarity": 0,
            "cost": 0,
            "order": 0,
            "unlocked": True,
        }
    )
    base.config = lua.table_from({})
    lua.globals().G.P_CENTERS["c_base"] = base
    enhancement_specs = [
        ("m_bonus", "Bonus", 2, "Bonus Card", {"bonus": 30}),
        ("m_mult", "Mult", 3, "Mult Card", {"mult": 4}),
        ("m_wild", "Wild Card", 4, "Wild Card", {}),
        ("m_glass", "Glass Card", 5, "Glass Card", {"Xmult": 2, "extra": 4}),
        ("m_steel", "Steel Card", 6, "Steel Card", {"h_x_mult": 1.5}),
        ("m_stone", "Stone Card", 7, "Stone Card", {"bonus": 50}),
        ("m_gold", "Gold Card", 8, "Gold Card", {"h_dollars": 3}),
        ("m_lucky", "Lucky Card", 9, "Lucky Card", {"mult": 20, "p_dollars": 20}),
    ]
    enhancement_pool = []
    for content_id, name, order, effect, config in enhancement_specs:
        center = lua.table_from(
            {
                "key": content_id,
                "name": name,
                "set": "Enhanced",
                "rarity": 0,
                "cost": 0,
                "order": order,
                "unlocked": True,
                "effect": effect,
            }
        )
        center.config = lua.table_from(config)
        lua.globals().G.P_CENTERS[content_id] = center
        enhancement_pool.append(center)
    lua.globals().G.P_CENTER_POOLS["Enhanced"] = lua.table_from(enhancement_pool)
    fronts = {}
    for suit_code, suit_name in [
        ("C", "Clubs"),
        ("D", "Diamonds"),
        ("H", "Hearts"),
        ("S", "Spades"),
    ]:
        for rank_code, rank_name in [
            ("2", "2"),
            ("3", "3"),
            ("4", "4"),
            ("5", "5"),
            ("6", "6"),
            ("7", "7"),
            ("8", "8"),
            ("9", "9"),
            ("T", "10"),
            ("J", "Jack"),
            ("Q", "Queen"),
            ("K", "King"),
            ("A", "Ace"),
        ]:
            key = f"{suit_code}_{rank_code}"
            rank_id = {"T": 10, "J": 11, "Q": 12, "K": 13, "A": 14}.get(
                rank_code, int(rank_code) if rank_code.isdigit() else 0
            )
            fronts[key] = lua.table_from(
                {
                    "key": key,
                    "name": f"{rank_name} of {suit_name}",
                    "value": rank_name,
                    "suit": suit_name,
                    "id": rank_id,
                }
            )
    lua.globals().G.P_CARDS = lua.table_from(fronts)
    for rarity in [1, 2, 3, 4]:
        pool = [
            lua.globals().G.P_CENTERS[item["id"]]
            for item in sorted(
                [joker for joker in content["jokers"] if joker["rarity"] == rarity],
                key=lambda joker: joker["order"],
            )
        ]
        lua.globals().G.P_JOKER_RARITY_POOLS[rarity] = lua.table_from(pool)
    for card_type in ["Tarot", "Planet", "Spectral", "Voucher", "Booster"]:
        pool = [
            lua.globals().G.P_CENTERS[item["id"]] for item in items if item.get("set") == card_type
        ]
        lua.globals().G.P_CENTER_POOLS[card_type] = lua.table_from(pool)
    return lua


def generate(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    lua = build_lua(reference, content)
    shop_area = lua.table_from({"T": lua.table_from({"x": 0, "y": 0, "w": 1, "h": 1})})
    pack_area = lua.table_from({"T": lua.table_from({"x": 0, "y": 0, "w": 1, "h": 1})})
    cases = []
    specifications = [
        ("Joker", "sho", False, "CREATE0000", False, None),
        ("Joker", "sho", False, "CREATE0001", False, None),
        ("Joker", "buf", True, "CREATE0002", False, None),
        ("Tarot", "sho", False, "CREATE0003", False, None),
        ("Tarot", "ar1", True, "CREATE0004", False, None),
        ("Planet", "sho", False, "CREATE0005", False, None),
        ("Planet", "pl1", True, "CREATE0006", False, None),
        ("Spectral", "sho", False, "CREATE0007", False, None),
        ("Spectral", "spe", True, "CREATE0008", False, None),
        ("Tarot", "ar1", True, "SOUL00129", False, None),
        ("Planet", "pl1", True, "SOUL00375", False, None),
        ("Spectral", "spe", True, "SOUL00000", False, None),
        ("Spectral", "spe", True, "SOUL00174", False, None),
        ("Tarot", "emp", False, "CREATE0009", False, None),
        ("Planet", "pri", False, "CREATE0010", False, None),
        ("Tarot", "8ba", False, "CREATE0011", False, None),
        ("Spectral", "sixth", False, "CREATE0012", False, None),
        ("Tarot", "hal", False, "CREATE0013", False, None),
        ("Tarot", "vag", False, "CREATE0014", False, None),
        ("Tarot", "car", False, "CREATE0015", False, None),
        ("Tarot", "sup", False, "CREATE0016", False, None),
        ("Spectral", "sea", False, "CREATE0017", False, None),
        ("Joker", "sho", False, "SHOP0000", False, "j_card_sharp"),
        ("Joker", "sho", False, "SHOP0000", True, "j_card_sharp"),
    ]
    for card_type, append, soulable, seed, showman, used_joker in specifications:
        lua.execute(
            """
            G.GAME = {
              round_resets = {ante = 1}, used_jokers = {}, banned_keys = {}, pool_flags = {},
              edition_rate = 1,
              modifiers = {
                enable_eternals_in_shop = true,
                enable_perishables_in_shop = true,
                enable_rentals_in_shop = true
              },
              pseudorandom = {}, selected_back = {pos = {}},
              hands = {
                ['High Card']={visible=true,played=0}, ['Pair']={visible=true,played=0},
                ['Two Pair']={visible=true,played=0}, ['Three of a Kind']={visible=true,played=0},
                ['Straight']={visible=true,played=0}, ['Flush']={visible=true,played=0},
                ['Full House']={visible=true,played=0}, ['Four of a Kind']={visible=true,played=0},
                ['Straight Flush']={visible=true,played=0}, ['Five of a Kind']={visible=true,played=0},
                ['Flush House']={visible=true,played=0}, ['Flush Five']={visible=true,played=0}
              }
            }
            G.OVERLAY_MENU = false
            """
        )
        lua.globals().G.shop_jokers = shop_area
        lua.globals().G.pack_cards = pack_area
        lua.execute(
            "function set_seed(seed) G.GAME.pseudorandom={seed=seed}; "
            "G.GAME.pseudorandom.hashed_seed=pseudohash(seed) end"
        )
        lua.globals().set_seed(seed)
        lua.globals().SHOWMAN = showman
        if used_joker is not None:
            lua.globals().G.GAME.used_jokers = lua.table_from({used_joker: True})
        area = shop_area if append == "sho" else pack_area
        card = lua.globals().create_card(card_type, area, None, None, True, soulable, None, append)
        cases.append(
            {
                "type": card_type,
                "append": append,
                "soulable": soulable,
                "seed": seed,
                "showman": showman,
                "used_joker": used_joker,
                "key": card.config.center.key,
                "edition": edition_name(card.edition),
                "eternal": bool(card.eternal),
                "perishable": bool(card.perishable),
                "rental": bool(card.rental),
            }
        )
    return {"cases": cases}


def generate_sequences(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    lua = build_lua(reference, content)
    shop_area = lua.table_from({"T": lua.table_from({"x": 0, "y": 0, "w": 1, "h": 1})})
    pack_area = lua.table_from({"T": lua.table_from({"x": 0, "y": 0, "w": 1, "h": 1})})
    specifications = [
        ("joker_shop", "Joker", "sho", False, "SEQJOKERS", 4),
        ("joker_pack", "Joker", "buf", True, "SEQJOKERP", 4),
        ("tarot_shop", "Tarot", "sho", False, "SEQTAROTS", 4),
        ("planet_shop", "Planet", "sho", False, "SEQPLANETS", 4),
        ("spectral_shop", "Spectral", "sho", False, "SEQSPECTS", 4),
        ("tarot_pack", "Tarot", "ar1", True, "SEQTAROTP", 4),
        ("planet_pack", "Planet", "pl1", True, "SEQPLANETP", 4),
        ("spectral_pack", "Spectral", "spe", True, "SEQSPECTP", 4),
        ("tarot_pack_soul", "Tarot", "ar1", True, "SOUL00129", 4),
        ("planet_pack_soul", "Planet", "pl1", True, "SOUL00375", 4),
        ("spectral_pack_soul", "Spectral", "spe", True, "SOUL00000", 4),
        ("spectral_pack_black_hole", "Spectral", "spe", True, "SOUL00174", 4),
    ]
    cases = []
    for name, card_type, append, soulable, seed, count in specifications:
        lua.execute(
            """
            G.GAME = {
              round_resets = {ante = 1}, used_jokers = {}, used_vouchers = {},
              banned_keys = {}, pool_flags = {}, edition_rate = 1,
              modifiers = {
                enable_eternals_in_shop = true,
                enable_perishables_in_shop = true,
                enable_rentals_in_shop = true
              },
              pseudorandom = {}, selected_back = {pos = {}},
              hands = {
                ['High Card']={played=0}, ['Pair']={played=0},
                ['Two Pair']={played=0}, ['Three of a Kind']={played=0},
                ['Straight']={played=0}, ['Flush']={played=0},
                ['Full House']={played=0}, ['Four of a Kind']={played=0},
                ['Straight Flush']={played=0}, ['Five of a Kind']={played=0},
                ['Flush House']={played=0}, ['Flush Five']={played=0}
              }
            }
            G.OVERLAY_MENU = false
            function set_sequence_seed(seed)
              G.GAME.pseudorandom={seed=seed}
              G.GAME.pseudorandom.hashed_seed=pseudohash(seed)
            end
            """
        )
        lua.globals().G.shop_jokers = shop_area
        lua.globals().G.pack_cards = pack_area
        lua.globals().set_sequence_seed(seed)
        area = shop_area if append in {"sho"} else pack_area
        cards = []
        for _ in range(count):
            card = lua.globals().create_card(
                card_type, area, None, None, True, soulable, None, append
            )
            cards.append(
                {
                    "key": card.config.center.key,
                    "edition": edition_name(card.edition),
                    "eternal": bool(card.eternal),
                    "perishable": bool(card.perishable),
                    "rental": bool(card.rental),
                }
            )
        cases.append(
            {
                "name": name,
                "type": card_type,
                "append": append,
                "soulable": soulable,
                "seed": seed,
                "cards": cards,
                "used_jokers": sorted(lua.globals().G.GAME.used_jokers.keys()),
            }
        )
    return {"cases": cases}


def generate_playing_cards(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    lua = build_lua(reference, content)
    shop_area = lua.table_from({"T": lua.table_from({"x": 0, "y": 0, "w": 1, "h": 1})})
    pack_area = lua.table_from({"T": lua.table_from({"x": 0, "y": 0, "w": 1, "h": 1})})
    lua.execute(
        """
        function reset_game(seed, illusion)
          G.GAME = {
            round_resets = {ante = 1}, used_jokers = {}, banned_keys = {},
            edition_rate = 1, modifiers = {}, pseudorandom = {},
            selected_back = {pos = {}}, used_vouchers = {v_illusion = illusion}, hands = {}
          }
          G.OVERLAY_MENU = false
          G.GAME.pseudorandom = {seed = seed}
          G.GAME.pseudorandom.hashed_seed = pseudohash(seed)
        end
        function make_standard_card()
          local card = create_card(
            (pseudorandom(pseudoseed('stdset1')) > 0.6) and 'Enhanced' or 'Base',
            G.pack_cards, nil, nil, nil, true, nil, 'sta'
          )
          card:set_edition(poll_edition('standard_edition1', 2, true))
          if pseudorandom(pseudoseed('stdseal1')) > 0.8 then
            local seal = pseudorandom(pseudoseed('stdsealtype1'))
            if seal > 0.75 then card:set_seal('Red')
            elseif seal > 0.5 then card:set_seal('Blue')
            elseif seal > 0.25 then card:set_seal('Gold')
            else card:set_seal('Purple') end
          end
          return card
        end
        function make_shop_card()
          local card_type = 'Base'
          if G.GAME.used_vouchers.v_illusion and pseudorandom(pseudoseed('illusion')) > 0.6 then
            card_type = 'Enhanced'
          end
          local card = create_card(card_type, G.shop_jokers, nil, nil, nil, nil, nil, 'sho')
          if G.GAME.used_vouchers.v_illusion and pseudorandom(pseudoseed('illusion')) > 0.8 then
            local edition = pseudorandom(pseudoseed('illusion'))
            if edition > 0.85 then card:set_edition({polychrome = true})
            elseif edition > 0.5 then card:set_edition({holo = true})
            else card:set_edition({foil = true}) end
          end
          return card
        end
        """
    )
    lua.globals().G.shop_jokers = shop_area
    lua.globals().G.pack_cards = pack_area
    cases = []
    for mode, illusion, seeds in [
        ("standard", False, [f"CARD{i:04d}" for i in range(12)]),
        ("shop", True, [f"ILLU{i:04d}" for i in range(12)]),
        ("shop", False, [f"BASE{i:04d}" for i in range(4)]),
    ]:
        for seed in seeds:
            lua.globals().reset_game(seed, illusion)
            card = (
                lua.globals().make_standard_card()
                if mode == "standard"
                else lua.globals().make_shop_card()
            )
            cases.append(
                {
                    "mode": mode,
                    "illusion": illusion,
                    "seed": seed,
                    "rank": card.front.value,
                    "suit": card.front.suit,
                    "center": card.config.center.key,
                    "edition": edition_name(card.edition),
                    "seal": card.seal or "None",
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
        "--output", type=Path, default=Path("crates/balatro_core/data/create_card_golden.json")
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    write_json(args.output, generate(args.reference, args.content))
    playing_output = args.output.with_name("playing_card_golden.json")
    write_json(playing_output, generate_playing_cards(args.reference, args.content))
    sequence_output = args.output.with_name("create_card_sequence_golden.json")
    write_json(sequence_output, generate_sequences(args.reference, args.content))


if __name__ == "__main__":
    main()
