"""从官方 Lua 生成无界面消耗品使用黄金向量。"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from balatro_lua_source import materialize_reference
from lua_create_card_oracle import build_lua as build_card_lua
from lua_joker_oracle import HANDS
from lupa.luajit21 import LuaRuntime
from oracle_utils import edition_name, write_json


def build_lua(reference: Path, content: dict) -> LuaRuntime:
    lua = build_card_lua(reference, content)
    lua.execute(
        """
        Moveable = {extend = function() return {} end}
        MockCard = Card
        """
    )
    lua.execute((reference / "card.lua").read_text(encoding="utf-8"))
    lua.execute(
        """
        OfficialCard = Card
        Card = MockCard
        BaseMockCard = Card
        Card = function(...)
          local card = BaseMockCard(...)
          local args = {...}
          card.T = {x = args[1] or 0, y = args[2] or 0}
          card.config.card = card.front or {}
          card.base = card.front or {}
          card.debuff = false
          card.added_to_deck = false
          card.states = {visible = true}
          card.cost = (args[6] and args[6].cost) or 0
          function card:set_cost() end
          function card:set_base(front)
            local copy = {}
            for key, value in pairs(front) do copy[key] = value end
            self.base = copy
            self.config.card = copy
          end
          function card:change_suit(suit)
            local copy = {}
            for key, value in pairs(self.base) do copy[key] = value end
            copy.suit = suit
            self.base = copy
            self.config.card = copy
          end
          function card:set_ability(center)
            self.config.center = center
            self.ability = {
              set = center.set, name = center.name,
              consumeable = (center.set == 'Tarot' or center.set == 'Planet' or center.set == 'Spectral') and center.config or false,
              eternal = false, perishable = false, rental = false
            }
            if not G.OVERLAY_MENU then
              for key, value in pairs(G.P_CENTERS) do
                if value.name == center.name then G.GAME.used_jokers[key] = true end
              end
            end
          end
          function card:add_to_deck() self.added_to_deck = true end
          function card:remove_from_deck() self.added_to_deck = false end
          function card:start_materialize() end
          function card:juice_up() end
          function card:flip() end
          function card:calculate_joker() return {} end
          function card:remove_from_area()
            for _, area in ipairs({G.hand, G.jokers, G.consumeables, G.deck}) do
              if area and area.cards then
                for i = #area.cards, 1, -1 do
                  if area.cards[i] == self then table.remove(area.cards, i) end
                end
              end
            end
            if G.playing_cards then
              for i = #G.playing_cards, 1, -1 do
                if G.playing_cards[i] == self then table.remove(G.playing_cards, i) end
              end
            end
          end
          function card:remove()
            self:remove_from_deck()
            self:remove_from_area()
            if not G.OVERLAY_MENU and G.GAME and G.GAME.used_jokers and self.ability then
              for key, value in pairs(G.P_CENTERS) do
                if value.name == self.ability.name and #find_joker(self.ability.name, true) == 0 then
                  G.GAME.used_jokers[key] = nil
                end
              end
            end
          end
          function card:start_dissolve() self:remove() end
          function card:shatter() self:remove() end
          return card
        end
        """
    )
    lua.execute(
        """
        Event = function(config) return config end
        G.E_MANAGER = {add_event = function(self, event)
          if event.func then event.func() end
          return true
        end}
        stop_use = function() end
        set_consumeable_usage = function() end
        update_hand_text = function() end
        delay = function() end
        play_sound = function() end
        check_for_unlock = function() end
        check_and_set_high_score = function() end
        inc_career_stat = function() end
        attention_text = function() end
        card_eval_status_text = function() end
        playing_card_joker_effects = function() end
        ease_dollars = function(mod) G.GAME.dollars = (G.GAME.dollars or 0) + (mod or 0) end
        ease_discard = function() end
        localize = function(value) return value end
        G.C = G.C or {}
        G.C.SECONDARY_SET = {Tarot = 'Tarot', Planet = 'Planet', Spectral = 'Spectral'}
        G.CARD_W, G.CARD_H = 1, 1
        G.STATE, G.STATES = 1, {SELECTING_HAND = 1, TAROT_PACK = 2, SPECTRAL_PACK = 3, PLANET_PACK = 4}
        function make_area(limit)
          local area = {cards = {}, highlighted = {}, config = {card_limit = limit}, T = {x = 0, y = 0, w = 1, h = 1}}
          function area:emplace(card)
            card.area = self
            table.insert(self.cards, card)
          end
          function area:remove_card(card)
            for i = #self.cards, 1, -1 do
              if self.cards[i] == card then table.remove(self.cards, i) end
            end
          end
          function area:change_size(delta) self.config.card_limit = self.config.card_limit + delta end
          function area:unhighlight_all() self.highlighted = {} end
          return area
        end
        """
    )
    return lua


def lua_get(value, key, default=None):
    if value is None:
        return default
    try:
        result = value[key]
    except (KeyError, TypeError):
        return default
    return default if result is None else result


def reset_game(lua: LuaRuntime, seed: str) -> None:
    lua.execute(
        """
        G.GAME = {
          dollars = 10, probabilities = {normal = 1}, ecto_minus = 1,
          modifiers = {enable_eternals_in_shop = true, enable_perishables_in_shop = true, enable_rentals_in_shop = true}, edition_rate = 1,
          round_resets = {ante = 1, hands = 4, discards = 3},
          current_round = {hands_left = 4, discards_left = 3, current_hand = {chips = 0, mult = 0}},
          used_jokers = {}, used_vouchers = {}, banned_keys = {}, pool_flags = {},
          consumeable_usage = {}, consumeable_usage_total = {tarot = 0, planet = 0, spectral = 0, tarot_planet = 0, all = 0},
          last_tarot_planet = 'c_strength', pseudorandom = {}, selected_back = {pos = {}}, hands = {}
        }
        G.hand = make_area(8)
        G.jokers = make_area(5)
        G.consumeables = make_area(2)
        G.deck = make_area(52)
        G.deck.cards = {}
        G.playing_cards = {}
        G.playing_card = 0
        G.OVERLAY_MENU = nil
        G.SETTINGS = G.SETTINGS or {}
        G.SETTINGS.GAMESPEED = 1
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
                "visible": True,
            }
        )
    lua.execute(
        "function set_seed(seed) G.GAME.pseudorandom={seed=seed}; "
        "G.GAME.pseudorandom.hashed_seed=pseudohash(seed) end"
    )
    lua.globals().set_seed(seed)


def make_play_card(
    lua: LuaRuntime,
    rank: int,
    suit: str,
    enhancement: str = "c_base",
    edition: str | None = None,
    seal: str | None = None,
    x: int = 0,
):
    rank_code = {10: "T", 11: "J", 12: "Q", 13: "K", 14: "A"}.get(rank, str(rank))
    front = lua.globals().G.P_CARDS[f"{suit[0]}_{rank_code}"]
    center = lua.globals().G.P_CENTERS[enhancement]
    card = lua.globals().Card(x, 0, 1, 1, front, center, {"playing_card": 1})
    card.playing_card = x + 1
    if edition is not None:
        card.set_edition(card, lua.table_from({edition: True}))
    if seal is not None:
        card.set_seal(card, seal)
    return card


def make_consumable(lua: LuaRuntime, key: str):
    center = lua.globals().G.P_CENTERS[key]
    card = lua.globals().Card(0, 0, 1, 1, lua.globals().G.P_CARDS["S_A"], center, {})
    card.use_consumeable = lua.globals().OfficialCard.use_consumeable
    card.calculate_joker = lua.globals().OfficialCard.calculate_joker
    return card


def make_joker(
    lua: LuaRuntime,
    key: str,
    edition: str | None = None,
    eternal: bool = False,
):
    center = lua.globals().G.P_CENTERS[key]
    card = lua.globals().Card(0, 0, 1, 1, lua.globals().G.P_CARDS["S_A"], center, {})
    card.ability.set = "Joker"
    card.ability.name = center.name
    card.ability.consumeable = False
    card.ability.eternal = eternal
    card.ability.perishable = False
    card.ability.rental = False
    card.sell_cost = max(1, int(center.cost) // 2)
    card.calculate_joker = lua.globals().OfficialCard.calculate_joker
    if edition is not None:
        card.set_edition(card, lua.table_from({edition: True}))
    lua.globals().G.jokers.emplace(lua.globals().G.jokers, card)
    return card


def snapshot(lua: LuaRuntime) -> dict:
    def card_info(card):
        return {
            "rank": int(card.base.id),
            "suit": str(card.base.suit),
            "center": str(card.config.center.key),
            "edition": edition_name(card.edition),
            "seal": card.seal or "None",
        }

    hand_cards = lua.globals().G.hand.cards
    joker_cards = lua.globals().G.jokers.cards
    consumable_cards = lua.globals().G.consumeables.cards
    return {
        "money": int(lua.globals().G.GAME.dollars),
        "hand_size": int(lua.globals().G.hand.config.card_limit),
        "hand": [card_info(hand_cards[index]) for index in range(1, len(hand_cards) + 1)],
        "jokers": [
            {
                "key": str(joker_cards[index].config.center.key),
                "edition": edition_name(joker_cards[index].edition),
                "eternal": bool(joker_cards[index].ability.eternal),
            }
            for index in range(1, len(joker_cards) + 1)
        ],
        "consumables": [
            str(consumable_cards[index].config.center.key)
            for index in range(1, len(consumable_cards) + 1)
        ],
        "levels": {hand: int(lua.globals().G.GAME.hands[hand].level) for hand in HANDS},
        "used_jokers": sorted(lua.globals().G.GAME.used_jokers.keys()),
    }


def generate(reference: Path, content_path: Path) -> dict:
    full_content = json.loads(content_path.read_text(encoding="utf-8"))
    content_list = full_content["consumables"]
    lua = build_lua(reference, full_content)
    cases = []
    for item in content_list:
        key = item["id"]
        reset_game(lua, "WHEEL0001" if key == "c_wheel_of_fortune" else f"CONSUMABLE:{key}")
        hand_specs = [
            (14, "Spades", "c_base", None, None),
            (14, "Hearts", "c_base", None, None),
            (13, "Clubs", "c_base", None, None),
            (12, "Diamonds", "c_base", None, None),
            (2, "Spades", "c_base", None, None),
            (3, "Hearts", "c_base", None, None),
            (4, "Clubs", "c_base", None, None),
            (5, "Diamonds", "c_base", None, None),
        ]
        cards = [
            make_play_card(lua, rank, suit, center, edition, seal, index)
            for index, (rank, suit, center, edition, seal) in enumerate(hand_specs)
        ]
        for card in cards:
            lua.globals().G.hand.emplace(lua.globals().G.hand, card)
            lua.globals().table.insert(lua.globals().G.playing_cards, card)
        target_count = 1
        if key in {
            "c_magician",
            "c_empress",
            "c_heirophant",
            "c_strength",
            "c_hanged_man",
            "c_death",
        }:
            target_count = 2
        elif key in {"c_star", "c_moon", "c_sun", "c_world"}:
            target_count = 3
        for card in cards[:target_count]:
            lua.globals().table.insert(lua.globals().G.hand.highlighted, card)
        consumable = make_consumable(lua, key)
        lua.globals().G.consumeables.emplace(lua.globals().G.consumeables, consumable)
        if key in {"c_wheel_of_fortune", "c_ectoplasm", "c_hex"}:
            jokers = [
                make_joker(lua, "j_jolly"),
                make_joker(lua, "j_blue_joker"),
                make_joker(lua, "j_greedy_joker", "foil"),
            ]
            consumable.eligible_strength_jokers = lua.table_from(jokers[:2])
            consumable.eligible_editionless_jokers = lua.table_from(jokers[:2])
        elif key == "c_ankh":
            make_joker(lua, "j_jolly")
            make_joker(lua, "j_blue_joker")
            make_joker(lua, "j_greedy_joker", eternal=True)
        elif key == "c_temperance":
            make_joker(lua, "j_jolly")
            make_joker(lua, "j_blue_joker")
            consumable.ability.money = 3
        try:
            lua.globals().G.consumeables.remove_card(lua.globals().G.consumeables, consumable)
            consumable.use_consumeable(consumable, lua.globals().G.consumeables)
        except Exception as error:
            raise RuntimeError(f"consumable {key} failed") from error
        cases.append({"id": key, "set": item["set"], "name": item["name"], "after": snapshot(lua)})
    return {"cases": cases}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--content", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument(
        "--output", type=Path, default=Path("crates/balatro_core/data/consumable_golden.json")
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    result = generate(args.reference, args.content)
    write_json(args.output, result)
    print({"cases": len(result["cases"])})


if __name__ == "__main__":
    main()
