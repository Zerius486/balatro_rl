"""用确定性合法动作策略生成 Balatro 自然完整对局逐帧轨迹。"""

from __future__ import annotations

import argparse
import json
from itertools import combinations
from pathlib import Path

from balatro_lua_source import materialize_reference
from lua_run_oracle import build_lua, play_first_five, populate
from lupa.luajit21 import LuaRuntime
from oracle_utils import edition_name, write_json


def snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME

    def cards(area):
        values = area.cards
        return [
            {
                "rank": int(values[index].base.id),
                "suit": str(values[index].base.suit),
                "serial": int(values[index].playing_card),
                "enhancement": str(values[index].config.center.key),
            }
            for index in range(1, len(values) + 1)
        ]

    state = int(lua.globals().G.STATE)
    state_name = {
        1: "blind_select",
        2: "playing",
        3: "hand_played",
        4: "shop",
        5: "pack_open",
        6: "round_end",
        8: "pack_open",
        9: "pack_open",
        10: "pack_open",
        11: "pack_open",
        12: "pack_open",
        7: "game_over",
        14: "round_end",
        15: "pack_target",
    }.get(state, str(state))
    return {
        "state": state_name,
        "ante": int(game.round_resets.ante),
        "blind_ante": int(game.round_resets.blind_ante),
        "blind": str(game.blind_on_deck),
        "boss": str(game.round_resets.blind_choices.Boss),
        "money": int(game.dollars),
        "hands_left": int(game.current_round.hands_left),
        "discards_left": int(game.current_round.discards_left),
        "chips": int(game.chips),
        "target": int(game.blind.chips),
        "deck": cards(lua.globals().G.deck),
        "hand": cards(lua.globals().G.hand),
        "discard": cards(lua.globals().G.discard),
        "small_tag": str(game.round_resets.blind_tags.Small),
        "big_tag": str(game.round_resets.blind_tags.Big),
        "voucher": str(game.current_round.voucher),
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def start_current_blind(lua: LuaRuntime) -> None:
    lua.execute(
        """
        local kind = G.GAME.blind_on_deck
        if kind == 'Boss' then
          G.GAME.round_resets.blind = G.P_BLINDS[G.GAME.round_resets.blind_choices.Boss]
        elseif kind == 'Big' then
          G.GAME.round_resets.blind = G.P_BLINDS.bl_big
        else
          G.GAME.round_resets.blind = G.P_BLINDS.bl_small
        end
        new_round()
        flush_events()
        if G.play then G.play.cards = {} end
        G.STATE = G.STATES.DRAW_TO_HAND
        G.FUNCS.draw_from_deck_to_hand()
        flush_events()
        for index = 1, #G.hand.cards do G.hand.cards[index].T.x = index end
        G.STATE = G.STATES.SELECTING_HAND
        """
    )


def finish_won_round(lua: LuaRuntime) -> None:
    lua.execute(
        """
        local kind = G.GAME.blind_on_deck
        G.round_eval = {T = {w = 10, h = 10}, alignment = {offset = {}}, remove = function() end}
        end_round()
        flush_events()
        if kind ~= 'Boss' then
          local next_kind = kind == 'Small' and 'Big' or 'Boss'
          G.GAME.round_resets.blind_states[next_kind] = 'Select'
          G.GAME.blind_on_deck = next_kind
        end
        G.FUNCS.evaluate_round()
        flush_events()
        """
    )


def enter_and_leave_shop(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.FUNCS.cash_out({config = {}})
        flush_events()
        G.shop_jokers = CardArea(0, 0, 2, 1, {card_limit = G.GAME.shop.joker_max, type = 'shop', highlight_limit = 1})
        G.shop_vouchers = CardArea(0, 0, 2, 1, {card_limit = 1, type = 'shop', highlight_limit = 1})
        G.shop_booster = CardArea(0, 0, 2, 1, {card_limit = 2, type = 'shop', highlight_limit = 1})
        G.UIDEF = G.UIDEF or {}
        G.UIDEF.shop = function() return {} end
        G.SHOP_SIGN = {alignment = {offset = {}}, remove = function() end}
        G:update_shop(0)
        flush_events()
        """
    )


def generate(reference: Path, content_path: Path, seed: str, deck_id: str, stake: int) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    lua = build_lua(reference, content)
    populate(lua, content)
    lua.globals().deck_id = deck_id
    lua.execute(
        """
        G.SETTINGS.tutorial_progress = nil
        G.GAME = {viewed_back = G.P_CENTERS[deck_id]}
        G.STATE = G.STATES.BLIND_SELECT
        G.STAGE = G.STAGES.RUN
        """
    )
    lua.globals().G.start_run(lua.globals().G, lua.table_from({"seed": seed, "stake": stake}))
    lua.globals().flush_events()
    lua.execute("G.GAME.blind_on_deck = G.GAME.blind_on_deck or 'Small'")
    trace = [snapshot(lua)]
    for _ in range(500):
        state = int(lua.globals().G.STATE)
        if state == 7:
            break
        if state == 1:
            start_current_blind(lua)
            trace.append(snapshot(lua))
        elif state == 2:
            play_first_five(lua)
            lua.execute(
                "G.STATE = G.STATES.SELECTING_HAND; "
                "for index = 1, #G.hand.cards do G.hand.cards[index].T.x = index end"
            )
            won = float(lua.globals().G.GAME.chips) >= float(lua.globals().G.GAME.blind.chips)
            if not won and int(lua.globals().G.GAME.current_round.hands_left) <= 0:
                lua.execute("G.STATE = G.STATES.GAME_OVER")
                trace.append(snapshot(lua))
                break
            if won:
                finish_won_round(lua)
                trace.append(snapshot(lua))
                enter_and_leave_shop(lua)
                trace.append(snapshot(lua))
                lua.execute("G.FUNCS.toggle_shop({}); flush_events()")
                trace.append(snapshot(lua))
            else:
                trace.append(snapshot(lua))
        elif state == 4:
            lua.execute("G.FUNCS.toggle_shop({}); flush_events()")
            trace.append(snapshot(lua))
        else:
            raise RuntimeError(f"unexpected state {state}")
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "trace": trace}


BOOSTER_KEY_MAP = {
    "p_arcana_normal_1": "booster_arcana_normal",
    "p_arcana_normal_2": "booster_arcana_normal",
    "p_arcana_jumbo_1": "booster_arcana_jumbo",
    "p_arcana_jumbo_2": "booster_arcana_jumbo",
    "p_arcana_mega_1": "booster_arcana_mega",
    "p_arcana_mega_2": "booster_arcana_mega",
    "p_celestial_normal_1": "booster_celestial_normal",
    "p_celestial_normal_2": "booster_celestial_normal",
    "p_celestial_jumbo_1": "booster_celestial_jumbo",
    "p_celestial_jumbo_2": "booster_celestial_jumbo",
    "p_celestial_mega_1": "booster_celestial_mega",
    "p_celestial_mega_2": "booster_celestial_mega",
    "p_spectral_normal_1": "booster_spectral_normal",
    "p_spectral_normal_2": "booster_spectral_normal",
    "p_spectral_jumbo_1": "booster_spectral_jumbo",
    "p_spectral_jumbo_2": "booster_spectral_jumbo",
    "p_spectral_mega_1": "booster_spectral_mega",
    "p_spectral_mega_2": "booster_spectral_mega",
    "p_standard_normal_1": "booster_standard_normal",
    "p_standard_normal_2": "booster_standard_normal",
    "p_standard_jumbo_1": "booster_standard_jumbo",
    "p_standard_jumbo_2": "booster_standard_jumbo",
    "p_standard_mega_1": "booster_standard_mega",
    "p_standard_mega_2": "booster_standard_mega",
    "p_buffoon_normal_1": "booster_buffoon_normal",
    "p_buffoon_normal_2": "booster_buffoon_normal",
    "p_buffoon_jumbo_1": "booster_buffoon_jumbo",
    "p_buffoon_jumbo_2": "booster_buffoon_jumbo",
    "p_buffoon_mega_1": "booster_buffoon_mega",
    "p_buffoon_mega_2": "booster_buffoon_mega",
}


def canonical_booster_key(key: str) -> str:
    return BOOSTER_KEY_MAP.get(key, key)


def action_snapshot(lua: LuaRuntime) -> dict:
    result = snapshot(lua)
    game = lua.globals().G.GAME
    usage = game.consumeable_usage_total or lua.table()

    def inventory_card(card):
        return {
            "key": str(card.config.center.key),
            "edition": edition_name(card),
            "eternal": bool(card.eternal),
            "perishable": bool(card.perishable),
            "rental": bool(card.rental),
        }

    def shop_card(card):
        key = str(card.config.center.key)
        if str(card.config.center.set) == "Booster":
            key = canonical_booster_key(key)
        return {**inventory_card(card), "key": key, "cost": int(card.cost)}

    def pack_card(card):
        return {
            **inventory_card(card),
            "rank": int(card.base.id) if card.base and card.base.id else None,
            "suit": str(card.base.suit) if card.base and card.base.suit else None,
            "seal": card.seal or "None",
        }

    def cards(area):
        return [inventory_card(area.cards[index]) for index in range(1, len(area.cards) + 1)]

    pack_cards = lua.globals().G.pack_cards
    result.update(
        {
            "jokers": cards(lua.globals().G.jokers),
            "consumables": cards(lua.globals().G.consumeables),
            "shop_jokers": [
                shop_card(lua.globals().G.shop_jokers.cards[index])
                for index in range(1, len(lua.globals().G.shop_jokers.cards) + 1)
            ]
            if lua.globals().G.shop_jokers
            else [],
            "shop_vouchers": [
                shop_card(lua.globals().G.shop_vouchers.cards[index])
                for index in range(1, len(lua.globals().G.shop_vouchers.cards) + 1)
            ]
            if lua.globals().G.shop_vouchers
            else [],
            "shop_booster": [
                shop_card(lua.globals().G.shop_booster.cards[index])
                for index in range(1, len(lua.globals().G.shop_booster.cards) + 1)
            ]
            if lua.globals().G.shop_booster
            else [],
            "pack_cards": [
                pack_card(pack_cards.cards[index]) for index in range(1, len(pack_cards.cards) + 1)
            ]
            if pack_cards
            else [],
            "used_jokers": sorted({canonical_booster_key(str(key)) for key in game.used_jokers}),
            "used_vouchers": sorted(str(key) for key, value in game.used_vouchers.items() if value),
            "hand_size": int(lua.globals().G.hand.config.card_limit),
            "joker_slots": int(lua.globals().G.jokers.config.card_limit),
            "consumable_slots": int(lua.globals().G.consumeables.config.card_limit),
            "hand_levels": {
                str(key): int(value.level)
                for key, value in game.hands.items()
                if key != "Royal Flush"
            },
            "consumable_usage": {
                "tarot": int(usage.tarot or 0),
                "planet": int(usage.planet or 0),
                "spectral": int(usage.spectral or 0),
            },
            "reroll_cost": int(game.current_round.reroll_cost)
            if int(lua.globals().G.STATE) == 4
            else 0,
        }
    )
    return result


def lua_buy_joker(lua: LuaRuntime, index: int) -> None:
    lua.globals().buy_index = index
    lua.execute(
        """
        local card = G.shop_jokers.cards[buy_index + 1]
        G.FUNCS.buy_from_shop({config = {id = 'buy', ref_table = card}})
        flush_events()
        """
    )


def lua_buy_voucher(lua: LuaRuntime) -> None:
    lua.execute(
        """
        local voucher = G.shop_vouchers.cards[1]
        G.FUNCS.use_card({config = {ref_table = voucher}})
        flush_events()
        """
    )


TARGET_RANGES = {
    "c_magician": (1, 2),
    "c_empress": (1, 2),
    "c_heirophant": (1, 2),
    "c_strength": (1, 2),
    "c_hanged_man": (1, 2),
    "c_lovers": (1, 1),
    "c_chariot": (1, 1),
    "c_justice": (1, 1),
    "c_devil": (1, 1),
    "c_tower": (1, 1),
    "c_death": (2, 2),
    "c_star": (1, 3),
    "c_moon": (1, 3),
    "c_sun": (1, 3),
    "c_world": (1, 3),
    "c_talisman": (1, 1),
    "c_aura": (1, 1),
    "c_deja_vu": (1, 1),
    "c_trance": (1, 1),
    "c_medium": (1, 1),
    "c_cryptid": (1, 1),
}


def lua_buy_pack(lua: LuaRuntime, index: int) -> None:
    lua.globals().buy_index = index
    lua.execute(
        """
        G.pack_cards = CardArea(0, 0, 5, 1, {card_limit = 5, type = 'pack', highlight_limit = 1})
        G.handlist = {'High Card','Pair','Two Pair','Three of a Kind','Straight','Flush','Full House','Four of a Kind','Straight Flush'}
        local pack = G.shop_booster.cards[buy_index + 1]
        G.FUNCS.use_card({config = {ref_table = pack}})
        flush_events()
        if pack.ability.name:find('Arcana') or pack.ability.name:find('Spectral') then
          G.FUNCS.draw_from_deck_to_hand()
          flush_events()
          for index = 1, #G.hand.cards do G.hand.cards[index].T.x = index end
        end
        """
    )


def lua_pick_pack(lua: LuaRuntime, index: int) -> None:
    lua.globals().pick_index = index
    card = lua.globals().G.pack_cards.cards[index + 1]
    if str(card.config.center.key) in TARGET_RANGES:
        lua.execute(
            """
            G.PACK_TARGET_CARD = G.pack_cards.cards[pick_index + 1]
            G.PACK_TARGET_STATE = G.STATE
            G.STATE = 15
            """
        )
        return
    lua.execute(
        """
        local choices = G.GAME.pack_choices
        local card = G.pack_cards.cards[pick_index + 1]
        G.FUNCS.use_card({config = {ref_table = card}})
        flush_events()
        if choices == nil or choices <= 1 then
          G.STATE = G.STATES.SHOP
          G.FUNCS.draw_from_hand_to_deck()
          flush_events()
          clear_card_area(G.pack_cards)
        end
        """
    )


def lua_use_pack_target(lua: LuaRuntime, indices: list[int]) -> None:
    lua.globals().pack_targets = lua.table_from(indices)
    lua.execute(
        """
        G.STATE = G.PACK_TARGET_STATE
        G.hand.highlighted = {}
        for _, index in ipairs(pack_targets) do
          table.insert(G.hand.highlighted, G.hand.cards[index + 1])
        end
        local choices = G.GAME.pack_choices
        G.FUNCS.use_card({config = {ref_table = G.PACK_TARGET_CARD}})
        flush_events()
        G.PACK_TARGET_CARD = nil
        G.PACK_TARGET_STATE = nil
        if choices == nil or choices <= 1 then
          G.STATE = G.STATES.SHOP
          G.FUNCS.draw_from_hand_to_deck()
          flush_events()
          clear_card_area(G.pack_cards)
        end
        """
    )


def lua_cancel_pack_target(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.STATE = G.PACK_TARGET_STATE
        G.PACK_TARGET_CARD = nil
        G.PACK_TARGET_STATE = nil
        """
    )


def lua_play_indices(lua: LuaRuntime, indices: list[int]) -> None:
    lua.globals().play_indices = lua.table_from(indices)
    lua.execute(
        """
        for _, card in ipairs(G.jokers.cards) do card:update(0) end
        G.hand.highlighted = {}
        for _, index in ipairs(play_indices) do
          table.insert(G.hand.highlighted, G.hand.cards[index + 1])
        end
        G.FUNCS.play_cards_from_highlighted()
        flush_events()
        if G.GAME.chips - G.GAME.blind.chips < 0 and G.GAME.current_round.hands_left >= 1 then
          G.STATE = G.STATES.DRAW_TO_HAND
          G.FUNCS.draw_from_deck_to_hand()
          flush_events()
        end
        """
    )


def lua_discard_indices(lua: LuaRuntime, indices: list[int]) -> None:
    lua.globals().discard_indices = lua.table_from(indices)
    lua.execute(
        """
        G.hand.highlighted = {}
        for _, index in ipairs(discard_indices) do
          table.insert(G.hand.highlighted, G.hand.cards[index + 1])
        end
        G.FUNCS.discard_cards_from_highlighted()
        flush_events()
        G.STATE = G.STATES.DRAW_TO_HAND
        G.FUNCS.draw_from_deck_to_hand()
        flush_events()
        """
    )


def lua_reroll(lua: LuaRuntime) -> None:
    lua.execute("G.FUNCS.reroll_shop({config = {}}); flush_events()")


def lua_sell_joker(lua: LuaRuntime, index: int) -> None:
    lua.globals().sell_index = index
    lua.execute(
        """
        local card = G.jokers.cards[sell_index + 1]
        G.FUNCS.sell_card({config = {ref_table = card}})
        flush_events()
        """
    )


def lua_use_consumable(lua: LuaRuntime, index: int) -> None:
    lua.globals().use_index = index
    lua.execute(
        """
        local card = G.consumeables.cards[use_index + 1]
        G.FUNCS.use_card({config = {ref_table = card}})
        flush_events()
        """
    )


HAND_BASE = {
    "High Card": (5, 1),
    "Pair": (10, 2),
    "Two Pair": (20, 2),
    "Three of a Kind": (30, 3),
    "Straight": (30, 4),
    "Flush": (35, 4),
    "Full House": (40, 4),
    "Four of a Kind": (60, 7),
    "Straight Flush": (100, 8),
    "Five of a Kind": (120, 12),
    "Flush House": (140, 14),
    "Flush Five": (160, 16),
}


def standard_hand_name(cards: list[tuple[int, str]]) -> str:
    ranks = sorted(rank for rank, _ in cards)
    counts = {rank: ranks.count(rank) for rank in set(ranks)}
    groups = sorted(counts.values(), reverse=True)
    flush = len({suit for _, suit in cards}) == 1
    unique = sorted(counts)
    straight = len(unique) == 5 and (unique[-1] - unique[0] == 4 or unique == [2, 3, 4, 5, 14])
    if groups == [5]:
        return "Flush Five" if flush else "Five of a Kind"
    if groups == [3, 2]:
        return "Flush House" if flush else "Full House"
    if groups == [4, 1]:
        return "Four of a Kind"
    if straight and flush:
        return "Straight Flush"
    if flush:
        return "Flush"
    if straight:
        return "Straight"
    if groups == [3, 1, 1]:
        return "Three of a Kind"
    if groups == [2, 2, 1]:
        return "Two Pair"
    if groups == [2, 1, 1, 1]:
        return "Pair"
    return "High Card"


def best_five_indices(lua: LuaRuntime) -> list[int]:
    hand = lua.globals().G.hand.cards
    values = [
        (int(hand[index].base.id), str(hand[index].base.suit)) for index in range(1, len(hand) + 1)
    ]
    count = min(5, len(values))
    best_indices = list(range(count))
    best_score = -1.0
    for indices in combinations(range(len(values)), count):
        name = standard_hand_name([values[index] for index in indices])
        chips, mult = HAND_BASE[name]
        score = chips * mult
        if score > best_score:
            best_score = score
            best_indices = list(indices)
    return best_indices


def usable_consumable_index(lua: LuaRuntime) -> int | None:
    consumables = lua.globals().G.consumeables.cards
    jokers = lua.globals().G.jokers.cards
    joker_limit = int(lua.globals().G.jokers.config.card_limit)
    consumable_limit = int(lua.globals().G.consumeables.config.card_limit)
    has_plain_joker = any(
        not card.edition or not any(card.edition.values()) for card in jokers.values()
    )
    for index in range(1, len(consumables) + 1):
        card = consumables[index]
        key = str(card.config.center.key)
        card_set = str(card.config.center.set)
        if card_set == "Planet" or key == "c_black_hole":
            return index - 1
        if key in {"c_ectoplasm", "c_hex", "c_wheel_of_fortune"} and has_plain_joker:
            return index - 1
        if key == "c_ankh" and 1 < len(jokers) < joker_limit:
            return index - 1
        if key == "c_soul" and len(jokers) < joker_limit:
            return index - 1
        if key in {"c_emperor", "c_high_priestess"} and len(consumables) < consumable_limit:
            return index - 1
        if (
            key == "c_fool"
            and lua.globals().G.GAME.last_tarot_planet
            and len(consumables) < consumable_limit
        ):
            return index - 1
    return None


def generate_action_case(
    reference: Path,
    content_path: Path,
    seed: str,
    deck_id: str,
    stake: int,
    shop_priority: str = "joker",
    reroll_limit: int = 0,
    sell_jokers: bool = False,
    use_consumables: bool = False,
    consumable_use_limit: int = 2,
    discard_once: bool = False,
    best_hand: bool = False,
    pick_consumables: bool = False,
    pick_targeted_consumables: bool = False,
    cancel_pack_target_once: bool = False,
) -> dict:
    """按确定性合法动作策略运行官方 Lua，并记录逐帧状态与动作。"""
    content = json.loads(content_path.read_text(encoding="utf-8"))
    lua = build_lua(reference, content)
    populate(lua, content)
    lua.execute("G.FUNCS.check_for_buy_space = function() return true end")
    lua.globals().deck_id = deck_id
    lua.execute(
        """
        G.SETTINGS.tutorial_progress = nil
        G.GAME = {viewed_back = G.P_CENTERS[deck_id]}
        G.STATE = G.STATES.BLIND_SELECT
        G.STAGE = G.STAGES.RUN
        """
    )
    lua.globals().G.start_run(lua.globals().G, lua.table_from({"seed": seed, "stake": stake}))
    lua.globals().flush_events()
    lua.execute("G.GAME.blind_on_deck = G.GAME.blind_on_deck or 'Small'")
    frames = [{"action": None, "state": action_snapshot(lua)}]

    def record(action):
        frames.append({"action": action, "state": action_snapshot(lua)})

    rerolls_this_shop = 0
    sold_this_shop = False
    consumables_used_this_shop = 0
    discarded_blinds = set()
    cancelled_pack_target = False

    for _ in range(500):
        state = int(lua.globals().G.STATE)
        if state == 7:
            break
        if state == 1:
            start_current_blind(lua)
            record({"kind": "select_blind"})
        elif state == 2:
            blind_key = (
                int(lua.globals().G.GAME.round_resets.ante),
                str(lua.globals().G.GAME.blind_on_deck),
            )
            if (
                discard_once
                and blind_key not in discarded_blinds
                and int(lua.globals().G.GAME.current_round.discards_left) > 0
            ):
                indices = list(range(min(3, len(lua.globals().G.hand.cards))))
                lua_discard_indices(lua, indices)
                lua.execute(
                    "G.STATE = G.STATES.SELECTING_HAND; "
                    "for index = 1, #G.hand.cards do G.hand.cards[index].T.x = index end"
                )
                discarded_blinds.add(blind_key)
                record({"kind": "discard", "indices": indices})
                continue
            indices = (
                best_five_indices(lua)
                if best_hand
                else list(range(min(5, len(lua.globals().G.hand.cards))))
            )
            lua_play_indices(lua, indices)
            lua.execute(
                "G.STATE = G.STATES.SELECTING_HAND; "
                "for index = 1, #G.hand.cards do G.hand.cards[index].T.x = index end"
            )

            won = float(lua.globals().G.GAME.chips) >= float(lua.globals().G.GAME.blind.chips)
            if not won and int(lua.globals().G.GAME.current_round.hands_left) <= 0:
                lua.execute("G.STATE = G.STATES.GAME_OVER")
                record({"kind": "play", "indices": indices})
                break
            if won:
                finish_won_round(lua)
            record({"kind": "play", "indices": indices})
        elif state == 14:
            rerolls_this_shop = 0
            sold_this_shop = False
            consumables_used_this_shop = 0
            enter_and_leave_shop(lua)
            record({"kind": "continue"})
        elif state == 4:
            money = int(lua.globals().G.GAME.dollars)
            if use_consumables and consumables_used_this_shop < consumable_use_limit:
                consumable_index = usable_consumable_index(lua)
                if consumable_index is not None:
                    lua_use_consumable(lua, consumable_index)
                    consumables_used_this_shop += 1
                    record({"kind": "use_consumable", "index": consumable_index, "targets": []})
                    continue
            if sell_jokers and not sold_this_shop and len(lua.globals().G.jokers.cards) > 0:
                lua_sell_joker(lua, 0)
                sold_this_shop = True
                record({"kind": "sell_joker", "index": 0})
                continue
            bought = False
            if (
                shop_priority == "voucher"
                and lua.globals().G.shop_vouchers
                and len(lua.globals().G.shop_vouchers.cards)
                and int(lua.globals().G.shop_vouchers.cards[1].cost) <= money
            ):
                lua_buy_voucher(lua)
                record({"kind": "buy_voucher"})
                bought = True
            if not bought and len(lua.globals().G.jokers.cards) < int(
                lua.globals().G.GAME.shop.joker_max
            ):
                for index in range(1, len(lua.globals().G.shop_jokers.cards) + 1):
                    if int(lua.globals().G.shop_jokers.cards[index].cost) <= money:
                        lua_buy_joker(lua, index - 1)
                        record({"kind": "buy_joker", "index": index - 1})
                        bought = True
                        break
            if (
                not bought
                and lua.globals().G.shop_vouchers
                and len(lua.globals().G.shop_vouchers.cards)
                and int(lua.globals().G.shop_vouchers.cards[1].cost) <= money
            ):
                lua_buy_voucher(lua)
                record({"kind": "buy_voucher"})
                bought = True
            if not bought and lua.globals().G.shop_booster:
                for index in range(1, len(lua.globals().G.shop_booster.cards) + 1):
                    if int(lua.globals().G.shop_booster.cards[index].cost) <= money:
                        lua_buy_pack(lua, index - 1)
                        record({"kind": "buy_pack", "index": index - 1})
                        bought = True
                        break
            if (
                not bought
                and rerolls_this_shop < reroll_limit
                and money >= int(lua.globals().G.GAME.current_round.reroll_cost)
            ):
                lua_reroll(lua)
                rerolls_this_shop += 1
                record({"kind": "reroll"})
                continue
            if not bought:
                lua.execute(
                    "G.FUNCS.toggle_shop({}); flush_events(); "
                    "clear_card_area(G.shop_jokers); clear_card_area(G.shop_vouchers); clear_card_area(G.shop_booster)"
                )
                record({"kind": "cash_out"})
        elif state == 15:
            if cancel_pack_target_once and not cancelled_pack_target:
                lua_cancel_pack_target(lua)
                cancelled_pack_target = True
                record({"kind": "skip_pack"})
                continue
            key = str(lua.globals().G.PACK_TARGET_CARD.config.center.key)
            minimum, _ = TARGET_RANGES[key]
            targets = list(range(min(minimum, len(lua.globals().G.hand.cards))))
            lua_use_pack_target(lua, targets)
            record({"kind": "use_consumable", "index": 0, "targets": targets})
        elif state in {5, 8, 9, 10, 11, 12}:
            picked = False
            indices = list(range(1, len(lua.globals().G.pack_cards.cards) + 1))
            if pick_consumables:
                indices.sort(
                    key=lambda index: (
                        0
                        if str(lua.globals().G.pack_cards.cards[index].config.center.set)
                        == "Planet"
                        else 1
                    )
                )
            for index in indices:
                card = lua.globals().G.pack_cards.cards[index]
                center_set = str(card.config.center.set)
                if center_set == "Joker" and len(lua.globals().G.jokers.cards) >= int(
                    lua.globals().G.GAME.shop.joker_max
                ):
                    continue
                if center_set in {"Tarot", "Planet", "Spectral"}:
                    key = str(card.config.center.key)
                    allowed = (
                        pick_consumables
                        and center_set == "Planet"
                        and len(lua.globals().G.consumeables.cards)
                        < int(lua.globals().G.consumeables.config.card_limit)
                    ) or (pick_targeted_consumables and key in TARGET_RANGES)
                    if not allowed:
                        continue
                lua_pick_pack(lua, index - 1)
                record({"kind": "open_pack", "index": index - 1})
                picked = True
                break
            if not picked:
                lua.execute(
                    "G.booster_pack = {alignment = {offset = {y = 0}}, remove = function() clear_card_area(G.pack_cards) end}; "
                    "G.FUNCS.skip_booster({config = {}}); flush_events(); "
                    "G.FUNCS.draw_from_hand_to_deck(); flush_events(); clear_card_area(G.pack_cards)"
                )
                record({"kind": "skip_pack"})
        else:
            raise RuntimeError(f"unexpected state {state}")
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "frames": frames}


def generate_all(reference: Path, content_path: Path) -> dict:
    specs = [
        ("NATURAL0001", "b_red", 1),
        ("NATURAL0002", "b_red", 1),
        ("NATURAL0003", "b_blue", 1),
        ("NATURAL0004", "b_black", 1),
        ("NATURAL0005", "b_erratic", 1),
        ("NATURAL0006", "b_red", 5),
        ("NATURAL0016", "b_red", 1),
    ]
    return {"cases": [generate(reference, content_path, *spec) for spec in specs]}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--content", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument(
        "--output", type=Path, default=Path("crates/balatro_core/data/natural_run_golden.json")
    )
    parser.add_argument("--seed", default="NATURAL0001")
    parser.add_argument("--deck-id", default="b_red")
    parser.add_argument("--stake", type=int, default=1)
    parser.add_argument("--all", action="store_true")
    parser.add_argument("--actions", action="store_true")
    parser.add_argument("--extended-actions", action="store_true")
    parser.add_argument("--targeted-actions", action="store_true")
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    if args.targeted_actions:
        specs = [
            ("ACTION0009", "b_red", 1, True),
            ("ACTION0025", "b_red", 1, False),
            ("ACTION0028", "b_red", 1, False),
            ("ACTION0048", "b_red", 1, False),
        ]
        result = {
            "cases": [
                generate_action_case(
                    args.reference,
                    args.content,
                    seed,
                    deck_id,
                    stake,
                    shop_priority="joker",
                    reroll_limit=2,
                    sell_jokers=True,
                    use_consumables=True,
                    consumable_use_limit=2,
                    discard_once=True,
                    best_hand=True,
                    pick_consumables=True,
                    pick_targeted_consumables=True,
                    cancel_pack_target_once=cancel_once,
                )
                for seed, deck_id, stake, cancel_once in specs
            ]
        }
        print(
            {
                "cases": len(result["cases"]),
                "frames": sum(len(case["frames"]) for case in result["cases"]),
            }
        )
    elif args.extended_actions:
        specs = [
            ("ACTION0002", "b_red", 1),
            ("ACTION0009", "b_red", 1),
            ("ACTION0010", "b_red", 1),
            ("ACTION0018", "b_red", 1),
        ]
        result = {
            "cases": [
                generate_action_case(
                    args.reference,
                    args.content,
                    *spec,
                    shop_priority="joker",
                    reroll_limit=2,
                    sell_jokers=True,
                    use_consumables=True,
                    consumable_use_limit=2,
                    discard_once=True,
                    best_hand=True,
                    pick_consumables=True,
                )
                for spec in specs
            ]
        }
        print(
            {
                "cases": len(result["cases"]),
                "frames": sum(len(case["frames"]) for case in result["cases"]),
            }
        )
    elif args.actions:
        specs = [
            ("ACTION0015", "b_red", 1, "joker"),
            ("ACTION0076", "b_red", 1, "joker"),
            ("ACTION0039", "b_red", 1, "voucher"),
            ("ACTION0080", "b_red", 1, "joker"),
        ]
        result = {
            "cases": [generate_action_case(args.reference, args.content, *spec) for spec in specs]
        }
        print(
            {
                "cases": len(result["cases"]),
                "frames": sum(len(case["frames"]) for case in result["cases"]),
            }
        )
    elif args.all:
        result = generate_all(args.reference, args.content)
        frames = sum(len(case["trace"]) for case in result["cases"])
        print({"cases": len(result["cases"]), "frames": frames})
    else:
        result = generate(args.reference, args.content, args.seed, args.deck_id, args.stake)
        print({"frames": len(result["trace"]), "final": result["trace"][-1]["state"]})
    write_json(args.output, result)


if __name__ == "__main__":
    main()
