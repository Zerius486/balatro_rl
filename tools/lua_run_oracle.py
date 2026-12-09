"""官方 Balatro 1.0.1o 运行时的无界面差分 harness。"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

from balatro_lua_source import materialize_reference
from lua_create_card_oracle import build_lua as build_card_lua
from lupa.luajit21 import LuaRuntime
from oracle_utils import edition_name, write_json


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
    """加载官方 Lua 模块，并补齐无界面运行所需的 mock UI/状态。"""
    lua = build_card_lua(reference, content)
    lua.execute(
        """
        Object = {}
        function Object:extend()
          local class = {}
          class.__index = class
          setmetatable(class, {
            __index = self,
            __call = function(cls, ...)
              local obj = setmetatable({}, cls)
              if obj.init then obj:init(...) end
              return obj
            end
          })
          return class
        end
        Moveable = Object:extend()
        function Moveable:init(x, y, w, h)
          self.T = {x = x or 0, y = y or 0, w = w or 1, h = h or 1, scale = 1}
          self.scale = {x = 1, y = 1}
          self.VT = self.T
          self.ID = (G.next_id or 0) + 1
          G.next_id = self.ID
          self.states = {
            collide = {can = false}, hover = {can = false},
            drag = {can = false}, click = {can = false}, focus = {is = false}, visible = true
          }
          self.children = {}
          self.role = {}
        end
        function Moveable:hard_set_T(x, y, w, h)
          self.T.x, self.T.y, self.T.w, self.T.h = x or self.T.x, y or self.T.y, w or self.T.w, h or self.T.h
        end
        function Moveable:set_alignment() end
        function Moveable:is(class) return getmetatable(self) == class end
        function Moveable:set_role(role) self.role = role or {} end
        function Moveable:set_sprite_pos() end
        function Moveable:define_draw_steps() end
        function Moveable:juice_up() end
        function Moveable:calculate_parrallax() end
        function Moveable:align_cards() end
        function Moveable:remove() end
        Sprite = Moveable:extend()
        function Sprite:init(...) Moveable.init(self, ...) end
        AnimatedSprite = Sprite:extend()
        UIBox = Moveable:extend()
        function UIBox:init(config)
          Moveable.init(self, 0, 0, 1, 1)
          self.config = config or {}
          self.alignment = {offset = {x = 0, y = 0}}
        end
        function UIBox:get_UIE_by_ID()
          return {states = {visible = true}, parent = {parent = {states = {visible = true}}}, config = {object = {update = function() end, pop_in = function() end, pop_out = function() end}}, update = function() end, juice_up = function() end}
        end
        function UIBox:recalculate() end
        function clear_card_area(area)
          if area and area.cards then
            while #area.cards > 0 do
              area.cards[#area.cards]:remove()
            end
          end
        end
        function UIBox:remove()
          if self == G.shop then
            clear_card_area(G.shop_jokers)
            clear_card_area(G.shop_vouchers)
            clear_card_area(G.shop_booster)
          elseif self == G.booster_pack then
            clear_card_area(G.pack_cards)
          end
        end
        """
    )
    lua.execute((reference / "card.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "cardarea.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "back.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "tag.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "blind.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "game.lua").read_text(encoding="utf-8"))
    lua.execute("G.FUNCS = G.FUNCS or {}")
    lua.execute((reference / "functions/state_events.lua").read_text(encoding="utf-8"))
    lua.execute((reference / "functions/button_callbacks.lua").read_text(encoding="utf-8"))
    ui_definitions = (reference / "functions/UI_definitions.lua").read_text(encoding="utf-8")
    shop_start = ui_definitions.index("  function create_card_for_shop(area)")
    shop_end = ui_definitions.index("  function create_shop_card_ui", shop_start)
    lua.execute(ui_definitions[shop_start:shop_end])
    lua.execute(
        """
        CardArea.align_cards = function() end
        CardArea.hard_set_T = function() end
        CardArea.set_ranks = function() end
        Game.set_globals = function() end
        Game.prep_stage = function() end
        copy_table = function(value)
          if type(value) ~= 'table' then return value end
          local out = {}
          for k, v in pairs(value) do out[k] = copy_table(v) end
          return out
        end
        localize = function(value) return value end
        HEX = function(value) return {value} end
        darken = function(value) return value end
        lighten = function(value) return value end
        mix_colours = function(a) return a end
        ease_colour = function() end
        get_blind_main_colour = function() return G.C.BLACK end
        get_front_spriteinfo = function() return G.ASSET_ATLAS.centers, {x = 0, y = 0} end
        discover_card = function() end
        unlock_card = function() end
        check_for_unlock = function() end
        check_and_set_high_score = function() end
        inc_career_stat = function() end
        play_sound = function() end
        attention_text = function() end
        juice_card = function() end
        Particles = function() return {fade = function() end} end
        DynaText = function() return {pop_out = function() end} end
        set_voucher_usage = function() end
        save_run = function() end
        add_round_eval_row = function(config)
          if config.name == 'bottom' then G.GAME.current_round.dollars = config.dollars end
        end
        ease_background_colour_blind = function() end
        prep_stage = function() end
        set_screen_positions = function() end
        reset_idol_card = function() end
        reset_mail_rank = function() end
        reset_ancient_card = function() end
        reset_castle_card = function() end
        create_UIBox_HUD = function() return {} end
        create_UIBox_HUD_blind = function() return {} end
        create_shop_card_ui = function() end
        unlock_notify = function() end
        save_settings = function() end
        generate_starting_seed = function() return 'HEADLESS' end
        add_tag = function(tag) table.insert(G.GAME.tags, tag) end
        add_joker = function(key, edition, from_deck)
          local card = create_card('Joker', G.jokers, nil, nil, nil, nil, key)
          card:add_to_deck()
          G.jokers:emplace(card)
          return card
        end
        Event = function(config) return config end
        BaseG = G
        G = Game()
        G:init()
        G.P_CENTERS = BaseG.P_CENTERS
        G.P_CARDS = BaseG.P_CARDS
        G.P_CENTER_POOLS = BaseG.P_CENTER_POOLS
        G.P_JOKER_RARITY_POOLS = BaseG.P_JOKER_RARITY_POOLS
        G.next_id = 0
        G.I = {CARD = {}, CARDAREA = {}}
        G.ARGS = {}
        G.TIMERS = {TOTAL = 0, REAL = 0, BACKGROUND = 0}
        G.real_dt = 0
        G.SPEEDFACTOR = 1
        G.VIBRATION = 0
        G.ROOM = {T = {x = 0, y = 0, w = 100, h = 100}, jiggle = 0}
        G.ROOM_ATTACH = {}
        G.ASSET_ATLAS = {centers = {}, Joker = {}, Tarot = {}, Planet = {}, Spectral = {}, Voucher = {}, Booster = {}, ui_1 = {}}
        G.ANIMATION_ATLAS = {blind_chips = {}}
        G.UIT = {ROOT = {}, R = {}, C = {}, O = {}, T = {}}
        G.C = {
          BLACK = {0, 0, 0, 1}, WHITE = {1, 1, 1, 1}, BLUE = {0, 0, 1, 1}, RED = {1, 0, 0, 1},
          GREEN = {0, 1, 0, 1}, GOLD = {1, 1, 0, 1}, PURPLE = {1, 0, 1, 1}, MONEY = {1, 1, 0, 1},
          DARK_EDITION = {0, 0, 0, 1}, EDITION = {0, 0, 0, 1}, UI = {}, DYN_UI = {},
          SUITS = {Spades = {0, 0, 0, 1}, Hearts = {1, 0, 0, 1}, Clubs = {0, 0, 0, 1}, Diamonds = {1, 0, 0, 1}},
          SECONDARY_SET = {Joker = {0, 0, 1, 1}, Tarot = {0, 1, 0, 1}, Planet = {0, 0, 1, 1}, Spectral = {1, 0, 1, 1}, Voucher = {1, 1, 0, 1}},
          UI_CHIPS = {0, 0, 0, 1}, UI_MULT = {1, 0, 0, 1}
        }
        G.SETTINGS = {tutorial_complete = true, GAMESPEED = 1, profile = 1}
        G.PROFILES = {[1] = {consumeable_usage = {}, joker_usage = {}, career_stats = {}}}
        G.STAGES = {RUN = 1}
        G.STATES = {
          BLIND_SELECT = 1, SELECTING_HAND = 2, HAND_PLAYED = 3, SHOP = 4,
          PACK_OPEN = 5, ROUND_END = 6, GAME_OVER = 7, TAROT_PACK = 8,
          SPECTRAL_PACK = 9, PLANET_PACK = 10, STANDARD_PACK = 11, BUFFOON_PACK = 12,
          DRAW_TO_HAND = 13, ROUND_EVAL = 14
        }
        G.CONTROLLER = {
          locks = {}, interrupt = {}, focused = {},
          cursor_hover = {T = {x = 0, y = 0, time = 0}},
          save_cardarea_focus = function() end,
          recall_cardarea_focus = function() end,
          snap_to = function() end
        }
        G.event_queue = {}
        G.E_MANAGER = {
          add_event = function(self, event) table.insert(G.event_queue, event) return true end,
          update = function() end
        }
        function flush_events()
          local index = 1
          while index <= #G.event_queue do
            local event = G.event_queue[index]
            if event.trigger == 'ease' and event.ref_table and event.ref_value and event.ease_to ~= nil then
              event.ref_table[event.ref_value] = event.ease_to
            end
            if event.func then
              if event.trigger == 'ease' then event.func(event.ease_to) else event.func() end
            end
            index = index + 1
          end
          G.event_queue = {}
        end
        G.FUNCS = BaseG.FUNCS or {}
        G.FUNCS.blind_chip_UI_scale = function() end
        Tag.yep = function(self, message, colour, func) if func then func() end end
        Tag.nope = function() end
        Tag.remove = function() end
        Tag.juice_up = function() end
        Card.flip = function() end
        Card.start_materialize = function() end
        Card.start_dissolve = function(self) self:remove() end
        Card.juice_up = function() end
        Card.explode = function(self) self:remove() end
        Card.remove = function(self)
          self:remove_from_deck()
          self:remove_from_area()
          for _, area in ipairs({G.hand, G.jokers, G.consumeables, G.deck, G.shop_jokers, G.shop_booster, G.shop_vouchers, G.pack_cards}) do
            if area and area.cards then
              for index = #area.cards, 1, -1 do
                if area.cards[index] == self then table.remove(area.cards, index) end
              end
            end
          end
          if not G.OVERLAY_MENU then
            for key, center in pairs(G.P_CENTERS) do
              if center.name == self.ability.name and #find_joker(self.ability.name, true) == 0 then
                G.GAME.used_jokers[key] = nil
              end
            end
          end
        end
        remove_nils = function() end
        highlight_card = function() end
        card_eval_status_text = function() end
        update_hand_text = function() end
        set_hand_usage = function() end
        ease_ante = function(mod) G.GAME.round_resets.ante = G.GAME.round_resets.ante + mod end
        G.P_BLINDS = {}
        G.P_TAGS = {}
        """
    )
    return lua


def populate(lua: LuaRuntime, content: dict) -> None:
    """把结构化内容目录写入 Lua 的 P_CENTERS/P_BLINDS/P_TAGS 等池。"""
    for item in content["decks"]:
        center = lua.table_from(
            {
                "key": item["id"],
                "name": item["name"],
                "set": "Back",
                "unlocked": True,
                "pos": lua.table_from({"x": 0, "y": 0}),
            }
        )
        center.config = to_lua(lua, item.get("config") or {})
        lua.globals().G.P_CENTERS[item["id"]] = center
    for item in content["tags"]:
        center = lua.table_from(
            {
                "key": item["id"],
                "name": item["name"],
                "set": "Tag",
                "pos": lua.table_from({"x": 0, "y": 0}),
                "min_ante": item["min_ante"],
            }
        )
        center.config = to_lua(lua, item.get("config") or {})
        lua.globals().G.P_TAGS[item["id"]] = center
    tag_pool = lua.table()
    for item in content["tags"]:
        center = lua.table_from(
            {
                "key": item["id"],
                "name": item["name"],
                "set": "Tag",
                "pos": lua.table_from({"x": 0, "y": 0}),
                "min_ante": item["min_ante"],
            }
        )
        center.config = to_lua(lua, item.get("config") or {})
        lua.globals().G.P_TAGS[item["id"]] = center
        lua.globals().G.P_CENTERS[item["id"]] = center
        lua.globals().table.insert(tag_pool, center)
    lua.globals().G.P_CENTER_POOLS["Tag"] = tag_pool
    for item in content["blinds"]:
        debuff = lua.table()
        match = re.search(r"debuff\s*=\s*\{([^}]*)\}", item["raw"])
        if match:
            for key, value in re.findall(r"(\w+)\s*=\s*'?([^',}]+)'?", match.group(1)):
                debuff[key] = int(value) if value.strip().isdigit() else value.strip()
        center = lua.table_from(
            {
                "key": item["id"],
                "name": item["name"],
                "set": "Blind",
                "pos": lua.table_from({"x": item["order"], "y": 0}),
                "dollars": item["reward"],
                "mult": item["multiplier"],
                "vars": lua.table(),
                "debuff": debuff,
                "boss": lua.table_from({"min": item["min_ante"], "max": item["max_ante"]})
                if item["id"] not in {"bl_small", "bl_big"}
                else None,
                "showdown": item["showdown"],
                "unlocked": True,
            }
        )
        lua.globals().G.P_BLINDS[item["id"]] = center
        lua.globals().G.P_CENTERS[item["id"]] = center
    booster_pool = lua.table()
    for item in content["booster_packs"]:
        center = lua.globals().G.P_CENTERS[item["id"]]
        config = {}
        match = re.search(r"config\s*=\s*\{([^}]*)\}", item["raw"])
        if match:
            for key, value in re.findall(r"(\w+)\s*=\s*([\d.]+)", match.group(1)):
                config[key] = float(value) if "." in value else int(value)
        center.config = lua.table_from(config)
        center.kind = item["kind"]
        lua.globals().table.insert(booster_pool, center)
    lua.globals().G.P_CENTER_POOLS["Booster"] = booster_pool
    for alias, target in {
        "p_buffoon_normal_1": "booster_buffoon_normal",
        "p_buffoon_normal_2": "booster_buffoon_normal",
        "p_arcana_mega_1": "booster_arcana_mega",
        "p_arcana_mega_2": "booster_arcana_mega",
        "p_celestial_mega_1": "booster_celestial_mega",
        "p_celestial_mega_2": "booster_celestial_mega",
        "p_spectral_normal_1": "booster_spectral_normal",
        "p_standard_mega_1": "booster_standard_mega",
        "p_buffoon_mega_1": "booster_buffoon_mega",
    }.items():
        source = lua.globals().G.P_CENTERS[target]
        center = lua.table_from(
            {
                "key": alias,
                "name": source.name,
                "set": "Booster",
                "rarity": 0,
                "cost": source.cost,
                "order": source.order,
                "config": source.config,
            }
        )
        lua.globals().G.P_CENTERS[alias] = center
    for item in content["vouchers"]:
        center = lua.globals().G.P_CENTERS[item["id"]]
        match = re.search(r"requires\s*=\s*\{([^}]*)\}", item["raw"])
        if match:
            requires = lua.table()
            for index, key in enumerate(re.findall(r"'([^']+)'", match.group(1)), 1):
                requires[index] = key
            center.requires = requires
    editions = {
        "e_base": ("Base", 0),
        "e_foil": ("Foil", 50),
        "e_holo": ("Holographic", 10),
        "e_polychrome": ("Polychrome", 1.5),
        "e_negative": ("Negative", 0),
    }
    for key, (name, extra) in editions.items():
        center = lua.table_from(
            {
                "key": key,
                "name": name,
                "set": "Edition",
                "discovered": True,
                "config": lua.table_from({"extra": extra}),
            }
        )
        lua.globals().G.P_CENTERS[key] = center
    lua.globals().G.CARD_W = 1
    lua.globals().G.CARD_H = 1
    lua.globals().G.P_CENTERS.b_red.pos = lua.table_from({"x": 0, "y": 0})


def snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    return {
        "seed": str(game.pseudorandom.seed),
        "ante": int(game.round_resets.ante),
        "blind_ante": int(game.round_resets.blind_ante),
        "dollars": int(game.dollars),
        "hands": int(game.round_resets.hands),
        "discards": int(game.round_resets.discards),
        "hand_size": int(lua.globals().G.hand.config.card_limit),
        "joker_slots": int(lua.globals().G.jokers.config.card_limit),
        "consumable_slots": int(lua.globals().G.consumeables.config.card_limit),
        "deck_size": len(lua.globals().G.deck.cards),
        "deck_cards": [
            {
                "rank": int(lua.globals().G.deck.cards[index].base.id),
                "suit": str(lua.globals().G.deck.cards[index].base.suit),
                "serial": int(lua.globals().G.deck.cards[index].playing_card),
            }
            for index in range(1, len(lua.globals().G.deck.cards) + 1)
        ],
        "jokers": [str(card.config.center.key) for card in lua.globals().G.jokers.cards.values()],
        "consumables": [
            str(card.config.center.key) for card in lua.globals().G.consumeables.cards.values()
        ],
        "vouchers": sorted(game.used_vouchers.keys()),
        "boss": str(game.round_resets.blind_choices.Boss),
        "small_tag": str(game.round_resets.blind_tags.Small),
        "big_tag": str(game.round_resets.blind_tags.Big),
        "voucher": str(game.current_round.voucher),
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def run_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    lua.globals().G.selected_back = lua.globals().G.P_CENTERS[deck_id]
    lua.globals().G.start_run(lua.globals().G, lua.table_from({"seed": seed, "stake": stake}))
    lua.globals().flush_events()
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": snapshot(lua)}


def skip_small_blind(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.GAME.blind_on_deck = 'Small'
        local tag = Tag(G.GAME.round_resets.blind_tags.Small)
        G.FUNCS.skip_blind({UIBox = {get_UIE_by_ID = function()
          return {config = {ref_table = tag}}
        end}})
        flush_events()
        """
    )


def start_small_blind(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.GAME.round_resets.blind = G.P_BLINDS.bl_small
        G.GAME.blind_on_deck = 'Small'
        new_round()
        flush_events()
        G.STATE = G.STATES.DRAW_TO_HAND
        G.FUNCS.draw_from_deck_to_hand()
        flush_events()
        """
    )


def skip_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    return {
        "money": int(game.dollars),
        "skips": int(game.skips),
        "blind_on_deck": str(game.blind_on_deck),
        "tags": [str(tag.key) for tag in game.tags.values()],
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def round_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    hand = lua.globals().G.hand.cards
    return {
        "hands_left": int(game.current_round.hands_left),
        "discards_left": int(game.current_round.discards_left),
        "target": int(game.blind.chips),
        "hand": [
            {
                "rank": int(hand[index].base.id),
                "suit": str(hand[index].base.suit),
                "serial": int(hand[index].playing_card),
            }
            for index in range(1, len(hand) + 1)
        ],
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def run_boss_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    run_boss_flow(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": boss_flow_snapshot(lua)}


def generate_boss_flows(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_boss_case(reference, content, *spec) for spec in specs]}


def run_skip_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    skip_small_blind(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": skip_snapshot(lua)}


def run_round_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    start_small_blind(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": round_snapshot(lua)}


def generate(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE5", "b_magic", 1),
        ("RUNORACLE6", "b_abandoned", 1),
        ("RUNORACLE7", "b_erratic", 1),
        ("RUNORACLE8", "b_red", 5),
        ("RUNORACLE9", "b_red", 8),
    ]
    return {"cases": [run_case(reference, content, *spec) for spec in specs]}


def discard_first_three(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.hand.highlighted = {}
        for index = 1, math.min(3, #G.hand.cards) do
          table.insert(G.hand.highlighted, G.hand.cards[index])
        end
        G.FUNCS.discard_cards_from_highlighted()
        flush_events()
        G.STATE = G.STATES.DRAW_TO_HAND
        G.FUNCS.draw_from_deck_to_hand()
        flush_events()
        """
    )


def play_first_five(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.hand.highlighted = {}
        for index = 1, math.min(5, #G.hand.cards) do
          table.insert(G.hand.highlighted, G.hand.cards[index])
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


def discard_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    hand = lua.globals().G.hand.cards
    return {
        "discards_left": int(game.current_round.discards_left),
        "discard_size": len(lua.globals().G.discard.cards),
        "hand": [
            {
                "rank": int(hand[index].base.id),
                "suit": str(hand[index].base.suit),
                "serial": int(hand[index].playing_card),
            }
            for index in range(1, len(hand) + 1)
        ],
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def play_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    hand = lua.globals().G.hand.cards
    return {
        "hands_left": int(game.current_round.hands_left),
        "chips": int(game.chips),
        "last_hand": str(game.last_hand_played),
        "hand_size": len(hand),
        "discard_size": len(lua.globals().G.discard.cards),
        "hand": [
            {
                "rank": int(hand[index].base.id),
                "suit": str(hand[index].base.suit),
                "serial": int(hand[index].playing_card),
            }
            for index in range(1, len(hand) + 1)
        ],
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def run_discard_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    start_small_blind(lua)
    discard_first_three(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": discard_snapshot(lua)}


def run_play_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    start_small_blind(lua)
    play_first_five(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": play_snapshot(lua)}


def generate_discards(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_discard_case(reference, content, *spec) for spec in specs]}


def generate_plays(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_play_case(reference, content, *spec) for spec in specs]}


def run_boss_flow(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.GAME.round_resets.blind = G.P_BLINDS[G.GAME.round_resets.blind_choices.Boss]
        G.GAME.blind_on_deck = 'Boss'
        new_round()
        flush_events()
        G.STATE = G.STATES.DRAW_TO_HAND
        G.FUNCS.draw_from_deck_to_hand()
        flush_events()
        """
    )
    play_first_five(lua)
    lua.execute(
        """
        G.GAME.chips = G.GAME.blind.chips
        ease_ante(1)
        G.GAME.current_round.voucher = get_next_voucher_key()
        G.GAME.round_resets.blind_states.Boss = 'Defeated'
        G.round_eval = {T = {w = 10, h = 10}, alignment = {offset = {}}, remove = function() end}
        G.FUNCS.evaluate_round()
        flush_events()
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
        G.FUNCS.toggle_shop({})
        flush_events()
        """
    )


def boss_flow_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    return {
        "state": int(lua.globals().G.STATE),
        "ante": int(game.round_resets.ante),
        "blind_ante": int(game.round_resets.blind_ante),
        "money": int(game.dollars),
        "boss": str(game.round_resets.blind_choices.Boss),
        "small_tag": str(game.round_resets.blind_tags.Small),
        "big_tag": str(game.round_resets.blind_tags.Big),
        "voucher": str(game.current_round.voucher),
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def open_shop(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.GAME.chips = G.GAME.blind.chips
        G.round_eval = {T = {w = 10, h = 10}, alignment = {offset = {}}, remove = function() end}
        G.FUNCS.evaluate_round()
        flush_events()
        G.FUNCS.cash_out({config = {}})
        flush_events()
        G.shop_jokers = CardArea(0, 0, 2, 1, {card_limit = G.GAME.shop.joker_max, type = 'shop', highlight_limit = 1})
        G.shop_vouchers = CardArea(0, 0, 2, 1, {card_limit = 1, type = 'shop', highlight_limit = 1})
        G.shop_booster = CardArea(0, 0, 2, 1, {card_limit = 2, type = 'shop', highlight_limit = 1})
        G.UIDEF = G.UIDEF or {}
        G.UIDEF.shop = function() return {} end
        G:update_shop(0)
        flush_events()
        """
    )


def shop_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME

    def cards(area):
        values = area.cards
        return [
            {
                "key": str(values[index].config.center.key),
                "cost": int(values[index].cost),
                "edition": edition_name(values[index]),
                "eternal": bool(values[index].eternal),
                "perishable": bool(values[index].perishable),
                "rental": bool(values[index].rental),
            }
            for index in range(1, len(values) + 1)
        ]

    return {
        "money": int(game.dollars),
        "state": int(lua.globals().G.STATE),
        "shop_jokers": cards(lua.globals().G.shop_jokers),
        "shop_vouchers": cards(lua.globals().G.shop_vouchers),
        "shop_booster": cards(lua.globals().G.shop_booster),
        "reroll_cost": int(game.current_round.reroll_cost),
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def run_shop_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    start_small_blind(lua)
    open_shop(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": shop_snapshot(lua)}


def generate_shops(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_shop_case(reference, content, *spec) for spec in specs]}


def redeem_voucher(lua: LuaRuntime) -> None:
    lua.execute(
        """
        local voucher = G.shop_vouchers.cards[1]
        G.FUNCS.use_card({config = {ref_table = voucher}})
        flush_events()
        """
    )


def voucher_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    return {
        "money": int(game.dollars),
        "used_vouchers": sorted(game.used_vouchers.keys()),
        "shop_vouchers": len(lua.globals().G.shop_vouchers.cards),
        "shop_slots": int(game.shop.joker_max),
        "tarot_rate": float(game.tarot_rate),
        "planet_rate": float(game.planet_rate),
        "edition_rate": float(game.edition_rate),
        "playing_card_rate": float(game.playing_card_rate),
        "consumable_slots": int(lua.globals().G.consumeables.config.card_limit),
        "discount_percent": int(game.discount_percent),
        "reroll_base": int(game.round_resets.reroll_cost),
        "interest_cap": int(game.interest_cap),
        "base_hands": int(game.round_resets.hands),
        "base_discards": int(game.round_resets.discards),
        "hand_size": int(lua.globals().G.hand.config.card_limit),
        "joker_slots": int(lua.globals().G.jokers.config.card_limit),
        "ante": int(game.round_resets.ante),
        "blind_ante": int(game.round_resets.blind_ante),
        "boss_rerolls": int(game.round_resets.boss_rerolled and 1 or 0),
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def open_first_pack(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.pack_cards = CardArea(0, 0, 5, 1, {card_limit = 5, type = 'pack', highlight_limit = 1})
        G.handlist = {'High Card','Pair','Two Pair','Three of a Kind','Straight','Flush','Full House','Four of a Kind','Straight Flush'}
        local pack = G.shop_booster.cards[1]
        G.FUNCS.use_card({config = {ref_table = pack}})
        flush_events()
        """
    )


def skip_opened_pack(lua: LuaRuntime) -> None:
    lua.execute(
        """
        G.booster_pack = {alignment = {offset = {y = 0}}, remove = function() clear_card_area(G.pack_cards) end}
        G.FUNCS.skip_booster({config = {}})
        flush_events()
        """
    )


def pack_skip_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME
    return {
        "state": int(lua.globals().G.STATE),
        "money": int(game.dollars),
        "hand_size": len(lua.globals().G.hand.cards),
        "deck_size": len(lua.globals().G.deck.cards),
        "pack_cards": len(lua.globals().G.pack_cards.cards),
        "used_jokers": sorted(game.used_jokers.keys()),
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def pack_snapshot(lua: LuaRuntime) -> dict:
    cards = lua.globals().G.pack_cards.cards

    def card_info(card):
        return {
            "key": str(card.config.center.key),
            "rank": int(card.base.id) if card.base and card.base.id else None,
            "suit": str(card.base.suit) if card.base and card.base.suit else None,
            "edition": edition_name(card),
            "seal": card.seal or "None",
        }

    return {
        "money": int(lua.globals().G.GAME.dollars),
        "pack_size": len(cards),
        "cards": [card_info(cards[index]) for index in range(1, len(cards) + 1)],
        "rng_states": {
            str(key): float(value)
            for key, value in lua.globals().G.GAME.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def reroll_shop(lua: LuaRuntime) -> None:
    lua.execute("G.FUNCS.reroll_shop({config = {}}); flush_events()")


def buy_first_shop_card(lua: LuaRuntime) -> None:
    lua.execute(
        """
        local card = G.shop_jokers.cards[1]
        G.FUNCS.buy_from_shop({config = {id = 'buy', ref_table = card}})
        flush_events()
        """
    )


def shop_action_snapshot(lua: LuaRuntime) -> dict:
    game = lua.globals().G.GAME

    def card_info(card):
        return {
            "key": str(card.config.center.key),
            "cost": int(card.cost),
            "edition": edition_name(card),
        }

    def cards(area):
        values = area.cards
        return [card_info(values[index]) for index in range(1, len(values) + 1)]

    return {
        "money": int(game.dollars),
        "jokers": cards(lua.globals().G.jokers),
        "consumables": [
            str(card.config.center.key) for card in lua.globals().G.consumeables.cards.values()
        ],
        "shop_jokers": cards(lua.globals().G.shop_jokers),
        "reroll_cost": int(game.current_round.reroll_cost),
        "rng_states": {
            str(key): float(value)
            for key, value in game.pseudorandom.items()
            if key not in {"seed", "hashed_seed"}
        },
    }


def run_voucher_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    start_small_blind(lua)
    open_shop(lua)
    redeem_voucher(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": voucher_snapshot(lua)}


def generate_vouchers(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_voucher_case(reference, content, *spec) for spec in specs]}


def run_pack_skip_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    start_small_blind(lua)
    open_shop(lua)
    open_first_pack(lua)
    skip_opened_pack(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": pack_skip_snapshot(lua)}


def generate_pack_skips(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_pack_skip_case(reference, content, *spec) for spec in specs]}


def run_pack_case(reference: Path, content: dict, seed: str, deck_id: str, stake: int) -> dict:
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
    start_small_blind(lua)
    open_shop(lua)
    open_first_pack(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": pack_snapshot(lua)}


def generate_packs(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_pack_case(reference, content, *spec) for spec in specs]}


def run_shop_action_case(
    reference: Path, content: dict, seed: str, deck_id: str, stake: int, action: str
) -> dict:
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
    start_small_blind(lua)
    open_shop(lua)
    if action == "reroll":
        reroll_shop(lua)
    else:
        buy_first_shop_card(lua)
    return {"seed": seed, "deck_id": deck_id, "stake": stake, "after": shop_action_snapshot(lua)}


def generate_shop_actions(reference: Path, content_path: Path, action: str) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_shop_action_case(reference, content, *spec, action) for spec in specs]}


def generate_skips(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_skip_case(reference, content, *spec) for spec in specs]}


def generate_rounds(reference: Path, content_path: Path) -> dict:
    content = json.loads(content_path.read_text(encoding="utf-8"))
    specs = [
        ("RUNORACLE", "b_red", 1),
        ("RUNORACLE2", "b_red", 1),
        ("RUNORACLE3", "b_blue", 1),
        ("RUNORACLE4", "b_black", 1),
        ("RUNORACLE7", "b_erratic", 1),
    ]
    return {"cases": [run_round_case(reference, content, *spec) for spec in specs]}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument(
        "--content", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument("--seed", default="RUNORACLE")
    parser.add_argument("--deck-id", default="b_red")
    parser.add_argument("--stake", type=int, default=1)
    parser.add_argument("--output", type=Path)
    parser.add_argument(
        "--mode",
        choices=[
            "init",
            "round",
            "skip",
            "discard",
            "play",
            "shop",
            "reroll",
            "buy",
            "pack",
            "packskip",
            "voucher",
            "boss",
        ],
        default="init",
    )
    args = parser.parse_args()
    args.reference = materialize_reference(args.reference)
    if args.output:
        result = {
            "init": generate,
            "round": generate_rounds,
            "skip": generate_skips,
            "discard": generate_discards,
            "play": generate_plays,
            "shop": generate_shops,
            "reroll": lambda reference, content: generate_shop_actions(
                reference, content, "reroll"
            ),
            "buy": lambda reference, content: generate_shop_actions(reference, content, "buy"),
            "pack": generate_packs,
            "packskip": generate_pack_skips,
            "voucher": generate_vouchers,
            "boss": generate_boss_flows,
        }[args.mode](args.reference, args.content)
        write_json(args.output, result)
        print({"cases": len(result["cases"])})
        return
    content = json.loads(args.content.read_text(encoding="utf-8"))
    print(
        json.dumps(run_case(args.reference, content, args.seed, args.deck_id, args.stake), indent=2)
    )


if __name__ == "__main__":
    main()
