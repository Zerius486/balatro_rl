"""从已验证的元数据生成结构化 Balatro 内容目录。

生成结果提交到仓库；来源链接和生成说明见 tools/content_sources.md。
"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path


class LuaTableParser:
    def __init__(self, text: str):
        self.text = text
        self.index = 0

    def skip_ws(self) -> None:
        while self.index < len(self.text) and self.text[self.index].isspace():
            self.index += 1

    def parse(self):
        self.skip_ws()
        if self.index >= len(self.text):
            return None
        if self.text[self.index] == "{":
            return self.parse_table()
        return self.parse_value()

    def parse_table(self):
        self.index += 1
        result = {}
        array_index = 1
        while True:
            self.skip_ws()
            if self.index >= len(self.text):
                raise ValueError("unterminated Lua table")
            if self.text[self.index] == "}":
                self.index += 1
                return result
            key = None
            if self.text[self.index] == "[":
                self.index += 1
                key = self.parse_value()
                self.skip_ws()
                if self.text[self.index] != "]":
                    raise ValueError("expected ]")
                self.index += 1
                self.skip_ws()
                if self.text[self.index] != "=":
                    raise ValueError("expected =")
                self.index += 1
            else:
                match = re.match(r"([A-Za-z_][A-Za-z0-9_]*)\s*=", self.text[self.index :])
                if match:
                    key = match.group(1)
                    self.index += match.end()
            value = self.parse_value()
            if key is None:
                result[array_index] = value
                array_index += 1
            else:
                result[str(key)] = value
            self.skip_ws()
            if self.index < len(self.text) and self.text[self.index] in ",;":
                self.index += 1

    def parse_value(self):
        self.skip_ws()
        if self.index >= len(self.text):
            return None
        char = self.text[self.index]
        if char == "{":
            return self.parse_table()
        if char in "'\"":
            return self.parse_string()
        match = re.match(r"-?\d+(?:\.\d+)?", self.text[self.index :])
        if match:
            self.index += match.end()
            value = match.group(0)
            return float(value) if "." in value else int(value)
        match = re.match(
            r"[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*", self.text[self.index :]
        )
        if match:
            self.index += match.end()
            value = match.group(0)
            if value == "true":
                return True
            if value == "false":
                return False
            if value == "nil":
                return None
            return value
        self.index += 1
        return char

    def parse_string(self):
        quote = self.text[self.index]
        self.index += 1
        result = []
        while self.index < len(self.text):
            char = self.text[self.index]
            self.index += 1
            if char == quote:
                return "".join(result)
            if char == "\\" and self.index < len(self.text):
                result.append(self.text[self.index])
                self.index += 1
            else:
                result.append(char)
        raise ValueError("unterminated string")


def extract_balanced(text: str, start: int) -> str:
    parser = LuaTableParser(text[start:])
    value = parser.parse()
    return json.dumps(value, ensure_ascii=False)


def clean_wikitext(text: str) -> str:
    text = re.sub(r"\{\{[Cc]t\|[^|]+\|([^{}]+)\}\}", r"\1", text)
    text = re.sub(r"<br\s*/?>", " ", text, flags=re.IGNORECASE)
    text = re.sub(r"<[^>]+>", "", text)
    text = text.replace("''", "'")
    return re.sub(r"\s+", " ", text).strip()


def parse_wiki_blocks(path: Path, marker: str) -> dict[str, dict]:
    if not path.exists():
        return {}
    lines = path.read_text(encoding="utf-8").splitlines()
    result = {}
    index = 0
    while index < len(lines):
        if marker not in lines[index]:
            index += 1
            continue
        block = [lines[index]]
        index += 1
        while index < len(lines):
            block.append(lines[index])
            if lines[index].strip() == "}}":
                break
            index += 1
        fields = {}
        for line in block:
            match = re.match(r"\|\s*([A-Za-z_]+)\s*=\s*(.*)", line)
            if match:
                fields[match.group(1)] = clean_wikitext(match.group(2))
        if "internalid" in fields:
            result[fields["internalid"]] = fields
        index += 1
    return result


def parse_definitions(path: Path, prefixes: tuple[str, ...]) -> dict[str, dict]:
    definitions = {}
    pattern = re.compile(
        r"^\s*(" + "|".join(re.escape(prefix) for prefix in prefixes) + r"[A-Za-z0-9_]*)\s*=\s*\{"
    )
    for line in path.read_text(encoding="utf-8", errors="ignore").splitlines():
        match = pattern.match(line)
        if not match:
            continue
        content_id = match.group(1)
        if content_id == "j_gluttenous_joker":
            content_id = "j_gluttonous_joker"
        start = line.find("{", match.start())
        try:
            config_start = line.find("config", start)
            config = None
            if config_start >= 0:
                equals = line.find("=", config_start)
                brace = line.find("{", equals)
                if brace >= 0:
                    config = json.loads(extract_balanced(line, brace))
        except (ValueError, json.JSONDecodeError):
            config = None
        name_match = re.search(r"\bname\s*=\s*(['\"])(.*?)\1", line)
        rarity_match = re.search(r"\brarity\s*=\s*(\d+)", line)
        cost_match = re.search(r"\bcost\s*=\s*(\d+)", line)
        set_match = re.search(r"\bset\s*=\s*(['\"])(.*?)\1", line)
        kind_match = re.search(r"\bkind\s*=\s*(['\"])(.*?)\1", line)
        order_match = re.search(r"\border\s*=\s*(\d+)", line)
        weight_match = re.search(r"\bweight\s*=\s*([0-9.]+)", line)
        unlocked_match = re.search(r"\bunlocked\s*=\s*(true|false)", line)
        min_ante_match = re.search(r"\bmin_ante\s*=\s*(\d+)", line)
        definitions[content_id] = {
            "id": content_id,
            "name": name_match.group(2) if name_match else content_id,
            "rarity": int(rarity_match.group(1)) if rarity_match else None,
            "cost": int(cost_match.group(1)) if cost_match else None,
            "set": set_match.group(2) if set_match else None,
            "kind": kind_match.group(2) if kind_match else None,
            "order": int(order_match.group(1)) if order_match else 0,
            "weight": float(weight_match.group(1)) if weight_match else 1.0,
            "unlocked": unlocked_match.group(1) == "true" if unlocked_match else True,
            "min_ante": int(min_ante_match.group(1)) if min_ante_match else 1,
            "config": config,
            "raw": line.strip(),
        }
    return definitions


def merge_wiki(definitions: dict[str, dict], wiki: dict[str, dict]) -> list[dict]:
    merged = []
    for content_id, definition in definitions.items():
        extra = wiki.get(content_id, {})
        merged.append(
            {
                **definition,
                "effect": extra.get("effect", definition.get("raw", "")),
                "unlock": extra.get("unlock", ""),
            }
        )
    return merged


TAG_EFFECTS = {
    "tag_uncommon": "Shop has a free Uncommon Joker",
    "tag_rare": "Shop has a free Rare Joker",
    "tag_negative": "Shop has a free Negative Joker",
    "tag_foil": "Shop has a free Foil Joker",
    "tag_holo": "Shop has a free Holographic Joker",
    "tag_polychrome": "Shop has a free Polychrome Joker",
    "tag_investment": "After defeating the Boss Blind, gain $25",
    "tag_voucher": "Adds a free Tier 1 Voucher to the next shop",
    "tag_boss": "Rerolls the next Boss Blind",
    "tag_standard": "Gives a free Mega Standard Pack",
    "tag_charm": "Gives a free Mega Arcana Pack",
    "tag_meteor": "Gives a free Mega Celestial Pack",
    "tag_buffoon": "Gives a free Mega Buffoon Pack",
    "tag_handy": "Gives $1 per played hand this run",
    "tag_garbage": "Gives $1 per unused discard this run",
    "tag_ethereal": "Gives a free Spectral Pack",
    "tag_coupon": "Initial cards and booster packs in the next shop are free",
    "tag_double": "Copies the next Tag",
    "tag_juggle": "Start the round with +3 hand size",
    "tag_d_six": "Rerolls all Jokers in the next shop",
    "tag_top_up": "Create up to 2 Common Jokers",
    "tag_skip": "Gives $5 per skipped Blind this run",
    "tag_orbital": "Upgrade a random poker hand by 3 levels",
    "tag_economy": "Doubles money (max $40)",
}

MODIFIERS = {
    "enhancements": [
        {"id": "m_bonus", "name": "Bonus Card", "effect": "+30 Chips"},
        {"id": "m_mult", "name": "Mult Card", "effect": "+4 Mult"},
        {"id": "m_wild", "name": "Wild Card", "effect": "Counts as every suit"},
        {"id": "m_glass", "name": "Glass Card", "effect": "X2 Mult, 1 in 4 chance to shatter"},
        {"id": "m_steel", "name": "Steel Card", "effect": "X1.5 Mult while held in hand"},
        {"id": "m_stone", "name": "Stone Card", "effect": "+50 Chips, no rank or suit"},
        {"id": "m_gold", "name": "Gold Card", "effect": "Earn $3 if held at end of round"},
        {"id": "m_lucky", "name": "Lucky Card", "effect": "1 in 5 for +20 Mult, 1 in 15 for $20"},
    ],
    "editions": [
        {"id": "e_foil", "name": "Foil", "effect": "+50 Chips"},
        {"id": "e_holo", "name": "Holographic", "effect": "+10 Mult"},
        {"id": "e_polychrome", "name": "Polychrome", "effect": "X1.5 Mult"},
        {"id": "e_negative", "name": "Negative", "effect": "+1 Joker slot"},
    ],
    "seals": [
        {"id": "seal_gold", "name": "Gold Seal", "effect": "Earn $3 when this card scores"},
        {"id": "seal_red", "name": "Red Seal", "effect": "Retrigger this card once"},
        {"id": "seal_blue", "name": "Blue Seal", "effect": "Create a Planet if held at round end"},
        {"id": "seal_purple", "name": "Purple Seal", "effect": "Create a Tarot when discarded"},
    ],
    "stickers": [
        {"id": "sticker_eternal", "name": "Eternal", "effect": "Cannot be sold or destroyed"},
        {"id": "sticker_perishable", "name": "Perishable", "effect": "Debuffed after 5 rounds"},
        {"id": "sticker_rental", "name": "Rental", "effect": "Costs $3 each round"},
    ],
}


def build_catalog(game_path: Path, wiki_dir: Path) -> dict:
    jokers = parse_definitions(game_path, ("j_",))
    consumables = parse_definitions(game_path, ("c_",))
    vouchers = parse_definitions(game_path, ("v_",))
    decks = parse_definitions(game_path, ("b_",))
    blinds = parse_definitions(game_path, ("bl_",))
    tags = parse_definitions(game_path, ("tag_",))
    boosters = parse_definitions(game_path, ("p_",))

    joker_wiki = parse_wiki_blocks(wiki_dir / "jokers.txt", "Register/joker/vanilla")
    consumable_wiki = parse_wiki_blocks(wiki_dir / "consumables.txt", "CargoStoreVConsumable")
    voucher_wiki = parse_wiki_blocks(wiki_dir / "vouchers.txt", "CargoStoreVVoucher")
    deck_wiki = parse_wiki_blocks(wiki_dir / "decks.txt", "CargoStoreVDeck")
    blind_wiki = parse_wiki_blocks(wiki_dir / "blinds.txt", "Register/blind/vanilla")

    joker_list = merge_wiki(jokers, joker_wiki)
    consumable_list = [
        item
        for item in merge_wiki(consumables, consumable_wiki)
        if item.get("set") in {"Tarot", "Planet", "Spectral"}
    ]
    voucher_list = merge_wiki(vouchers, voucher_wiki)
    deck_list = [item for item in merge_wiki(decks, deck_wiki) if item["id"] != "b_challenge"]
    blind_list = merge_wiki(blinds, blind_wiki)

    for blind in blind_list:
        raw = blind["raw"]
        mult = re.search(r"\bmult\s*=\s*([0-9.]+)", raw)
        dollars = re.search(r"\bdollars\s*=\s*(\d+)", raw)
        boss = re.search(r"\bboss\s*=\s*\{([^}]+)\}", raw)
        blind["multiplier"] = float(mult.group(1)) if mult else 1.0
        blind["reward"] = int(dollars.group(1)) if dollars else 0
        blind["showdown"] = bool(boss and "showdown" in boss.group(1))
        if boss:
            minimum = re.search(r"\bmin\s*=\s*(\d+)", boss.group(1))
            maximum = re.search(r"\bmax\s*=\s*(\d+)", boss.group(1))
            blind["min_ante"] = int(minimum.group(1)) if minimum else 1
            blind["max_ante"] = int(maximum.group(1)) if maximum else 8
        else:
            blind["min_ante"] = 1
            blind["max_ante"] = 8

    tag_list = []
    for tag in tags.values():
        tag_list.append(
            {
                **tag,
                "effect": TAG_EFFECTS.get(tag["id"], tag["raw"]),
            }
        )

    booster_list = []
    booster_groups: dict[tuple, dict] = {}
    for booster in boosters.values():
        config = booster.get("config") or {}
        key = (booster.get("kind"), booster.get("cost"), config.get("extra"), config.get("choose"))
        kind = str(booster.get("kind") or "Standard").lower()
        size = (
            "mega"
            if config.get("choose") == 2
            else "jumbo"
            if booster.get("cost") == 6
            else "normal"
        )
        if key not in booster_groups:
            booster_groups[key] = {
                "id": f"booster_{kind}_{size}",
                "name": booster["name"],
                "kind": booster.get("kind"),
                "size": size,
                "cost": booster.get("cost"),
                "options": config.get("extra"),
                "choose": config.get("choose"),
                "order": booster.get("order", 0),
                "weight": 0.0,
                "raw": booster.get("raw", ""),
            }
            booster_list.append(booster_groups[key])
        booster_groups[key]["order"] = min(booster_groups[key]["order"], booster.get("order", 0))
        booster_groups[key]["weight"] += booster.get("weight", 1.0)

    catalog = {
        "schema_version": 1,
        "game_version": "1.0.1o",
        "sources": [
            "https://balatromods.miraheze.org/wiki/Modded_Balatro_Wiki:Data/Vanilla_Jokers",
            "https://balatromods.miraheze.org/wiki/Modded_Balatro_Wiki:Data/Vanilla_Consumables",
            "https://balatromods.miraheze.org/wiki/Modded_Balatro_Wiki:Data/Vanilla_Vouchers",
            "https://balatromods.miraheze.org/wiki/Modded_Balatro_Wiki:Data/Vanilla_Decks",
            "https://balatromods.miraheze.org/wiki/Modded_Balatro_Wiki:Data/Vanilla_Blinds",
            "https://balatrowiki.org/w/Tags",
        ],
        "jokers": joker_list,
        "consumables": consumable_list,
        "vouchers": voucher_list,
        "decks": deck_list,
        "blinds": blind_list,
        "tags": tag_list,
        "booster_packs": booster_list,
        **MODIFIERS,
    }
    return catalog


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--game", type=Path, required=True)
    parser.add_argument("--wiki-dir", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    catalog = build_catalog(args.game, args.wiki_dir)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(catalog, ensure_ascii=False, indent=2), encoding="utf-8")
    print(
        {
            key: len(catalog[key])
            for key in [
                "jokers",
                "consumables",
                "vouchers",
                "decks",
                "blinds",
                "tags",
                "booster_packs",
                "enhancements",
                "editions",
                "seals",
                "stickers",
            ]
        }
    )


if __name__ == "__main__":
    main()
