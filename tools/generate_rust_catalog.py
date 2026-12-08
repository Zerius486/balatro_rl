"""从 content.json 生成强类型 Rust 内容枚举与元数据。"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path


def variant_name(content_id: str, prefix: str) -> str:
    name = content_id.removeprefix(prefix)
    parts = re.split(r"[^A-Za-z0-9]+", name)
    variant = "".join(part[:1].upper() + part[1:] for part in parts if part)
    if variant and variant[0].isdigit():
        variant = "Number" + variant
    return variant


def rust_string(value: object) -> str:
    return json.dumps(str(value), ensure_ascii=False)


def emit_enum(lines: list[str], name: str, variants: list[tuple[str, str]]) -> None:
    lines.append(
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]"
    )
    lines.append("#[repr(u16)]")
    lines.append(f"pub enum {name} {{")
    for variant, _ in variants:
        lines.append(f"    {variant},")
    lines.append("}")
    lines.append("")
    lines.append(f"impl {name} {{")
    lines.append(f"    pub const ALL: [{name}; {len(variants)}] = [")
    for variant, _ in variants:
        lines.append(f"        {name}::{variant},")
    lines.append("    ];")
    lines.append("")
    lines.append("    pub fn from_id(id: &str) -> Option<Self> {")
    lines.append("        match id {")
    for variant, content_id in variants:
        lines.append(f"            {rust_string(content_id)} => Some(Self::{variant}),")
    lines.append("            _ => None,")
    lines.append("        }")
    lines.append("    }")
    lines.append("")
    lines.append("    pub fn id(self) -> &'static str {")
    lines.append("        match self {")
    for variant, content_id in variants:
        lines.append(f"            Self::{variant} => {rust_string(content_id)},")
    lines.append("        }")
    lines.append("    }")
    lines.append("}")
    lines.append("")


def emit_metadata(
    lines: list[str],
    enum_name: str,
    def_name: str,
    const_name: str,
    entries: list[dict],
    variant_fn,
    fields: list[tuple[str, str]],
) -> None:
    has_float = any(field_type in {"f32", "f64"} for _, field_type in fields)
    derive = (
        "#[derive(Debug, Clone, Copy, PartialEq)]"
        if has_float
        else "#[derive(Debug, Clone, Copy, PartialEq, Eq)]"
    )
    lines.append(derive)
    lines.append(f"pub struct {def_name} {{")
    for key, field_type in fields:
        lines.append(f"    pub {key}: {field_type},")
    lines.append("}")
    lines.append("")
    lines.append(f"pub const {const_name}: &[{def_name}] = &[")
    for entry in entries:
        variant = variant_fn(entry)
        values = []
        for key, field_type in fields:
            if key == "kind":
                values.append(f"{enum_name}::{variant}")
            elif field_type == "&'static str":
                values.append(rust_string(entry.get(key, "")))
            elif field_type == "i32" or field_type == "u8":
                values.append(str(int(entry.get(key) or 0)))
            elif field_type in {"f32", "f64"}:
                values.append(str(float(entry.get(key) or 0)))
            elif field_type == "Rarity":
                rarity = int(entry.get("rarity") or 1)
                values.append(f"Rarity::from_number({rarity}).unwrap()")
            elif field_type == "bool":
                values.append("true" if entry.get(key) else "false")
            else:
                values.append("0")
        lines.append(
            f"    {def_name} {{ "
            + ", ".join(f"{key}: {value}" for (key, _), value in zip(fields, values))
            + " },"
        )
    lines.append("];")
    lines.append("")
    lines.append(f"impl {enum_name} {{")
    lines.append(f"    pub fn definition(self) -> &'static {def_name} {{")
    lines.append(f"        &{const_name}[self as usize]")
    lines.append("    }")
    lines.append("")
    for key, field_type in fields:
        if key in {"kind", "id"}:
            continue
        lines.append(f"    pub fn {key}(self) -> {field_type} {{ self.definition().{key} }}")
    lines.append("}")
    lines.append("")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--catalog", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    catalog = json.loads(args.catalog.read_text(encoding="utf-8"))

    lines: list[str] = []
    lines.append("//! Generated content enums and metadata. Do not edit by hand.")
    lines.append("")
    lines.append("use serde::{Deserialize, Serialize};")
    lines.append("")

    lines.append(
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]"
    )
    lines.append("#[repr(u8)]")
    lines.append("pub enum Rarity { Common = 1, Uncommon = 2, Rare = 3, Legendary = 4 }")
    lines.append("")
    lines.append("impl Rarity {")
    lines.append("    pub const fn from_number(value: u8) -> Option<Self> {")
    lines.append(
        "        match value { 1 => Some(Self::Common), 2 => Some(Self::Uncommon), 3 => Some(Self::Rare), 4 => Some(Self::Legendary), _ => None }"
    )
    lines.append("    }")
    lines.append("    pub fn name(self) -> &'static str {")
    lines.append(
        '        match self { Self::Common => "Common", Self::Uncommon => "Uncommon", Self::Rare => "Rare", Self::Legendary => "Legendary" }'
    )
    lines.append("    }")
    lines.append("}")
    lines.append("")

    joker_variants = [(variant_name(item["id"], "j_"), item["id"]) for item in catalog["jokers"]]
    emit_enum(lines, "JokerKind", joker_variants)
    emit_metadata(
        lines,
        "JokerKind",
        "JokerDefinition",
        "JOKER_DEFINITIONS",
        [{**item, "kind": item["id"]} for item in catalog["jokers"]],
        lambda item: variant_name(item["id"], "j_"),
        [
            ("kind", "JokerKind"),
            ("id", "&'static str"),
            ("name", "&'static str"),
            ("rarity", "Rarity"),
            ("cost", "i32"),
            ("order", "i32"),
            ("effect", "&'static str"),
        ],
    )

    tarot = [item for item in catalog["consumables"] if item.get("set") == "Tarot"]
    spectral = [item for item in catalog["consumables"] if item.get("set") == "Spectral"]
    emit_enum(lines, "TarotKind", [(variant_name(item["id"], "c_"), item["id"]) for item in tarot])
    emit_enum(
        lines, "SpectralKind", [(variant_name(item["id"], "c_"), item["id"]) for item in spectral]
    )
    emit_metadata(
        lines,
        "TarotKind",
        "TarotDefinition",
        "TAROT_DEFINITIONS",
        [{**item, "kind": item["id"]} for item in tarot],
        lambda item: variant_name(item["id"], "c_"),
        [
            ("kind", "TarotKind"),
            ("id", "&'static str"),
            ("name", "&'static str"),
            ("cost", "i32"),
            ("order", "i32"),
            ("effect", "&'static str"),
        ],
    )
    emit_metadata(
        lines,
        "SpectralKind",
        "SpectralDefinition",
        "SPECTRAL_DEFINITIONS",
        [{**item, "kind": item["id"]} for item in spectral],
        lambda item: variant_name(item["id"], "c_"),
        [
            ("kind", "SpectralKind"),
            ("id", "&'static str"),
            ("name", "&'static str"),
            ("cost", "i32"),
            ("order", "i32"),
            ("effect", "&'static str"),
        ],
    )

    emit_enum(
        lines,
        "VoucherKind",
        [(variant_name(item["id"], "v_"), item["id"]) for item in catalog["vouchers"]],
    )
    emit_metadata(
        lines,
        "VoucherKind",
        "VoucherDefinition",
        "VOUCHER_DEFINITIONS",
        [{**item, "kind": item["id"]} for item in catalog["vouchers"]],
        lambda item: variant_name(item["id"], "v_"),
        [
            ("kind", "VoucherKind"),
            ("id", "&'static str"),
            ("name", "&'static str"),
            ("cost", "i32"),
            ("order", "i32"),
            ("effect", "&'static str"),
        ],
    )

    emit_enum(
        lines,
        "DeckKind",
        [(variant_name(item["id"], "b_"), item["id"]) for item in catalog["decks"]],
    )
    emit_metadata(
        lines,
        "DeckKind",
        "DeckDefinition",
        "DECK_DEFINITIONS",
        [{**item, "kind": item["id"]} for item in catalog["decks"]],
        lambda item: variant_name(item["id"], "b_"),
        [
            ("kind", "DeckKind"),
            ("id", "&'static str"),
            ("name", "&'static str"),
            ("effect", "&'static str"),
        ],
    )

    emit_enum(
        lines,
        "TagKind",
        [(variant_name(item["id"], "tag_"), item["id"]) for item in catalog["tags"]],
    )
    emit_metadata(
        lines,
        "TagKind",
        "TagDefinition",
        "TAG_DEFINITIONS",
        [{**item, "kind": item["id"]} for item in catalog["tags"]],
        lambda item: variant_name(item["id"], "tag_"),
        [
            ("kind", "TagKind"),
            ("id", "&'static str"),
            ("name", "&'static str"),
            ("min_ante", "u8"),
            ("order", "i32"),
            ("effect", "&'static str"),
        ],
    )

    emit_enum(
        lines,
        "BoosterKind",
        [(variant_name(item["id"], "booster_"), item["id"]) for item in catalog["booster_packs"]],
    )
    emit_metadata(
        lines,
        "BoosterKind",
        "BoosterDefinition",
        "BOOSTER_DEFINITIONS",
        [{**item, "kind": item["id"]} for item in catalog["booster_packs"]],
        lambda item: variant_name(item["id"], "booster_"),
        [
            ("kind", "BoosterKind"),
            ("id", "&'static str"),
            ("name", "&'static str"),
            ("cost", "i32"),
            ("options", "i32"),
            ("choose", "i32"),
            ("order", "i32"),
            ("weight", "f64"),
        ],
    )

    bosses = [item for item in catalog["blinds"] if item["id"] not in {"bl_small", "bl_big"}]
    emit_enum(lines, "BossId", [(variant_name(item["id"], "bl_"), item["id"]) for item in bosses])
    emit_metadata(
        lines,
        "BossId",
        "BossDefinition",
        "BOSS_DEFINITIONS",
        [{**item, "kind": item["id"], "cost": item.get("reward", 0)} for item in bosses],
        lambda item: variant_name(item["id"], "bl_"),
        [
            ("kind", "BossId"),
            ("id", "&'static str"),
            ("name", "&'static str"),
            ("cost", "i32"),
            ("min_ante", "u8"),
            ("max_ante", "u8"),
            ("showdown", "bool"),
            ("multiplier", "i32"),
            ("effect", "&'static str"),
        ],
    )

    lines.append('pub const CATALOG_JSON: &str = include_str!("../data/content.json");')
    lines.append("")
    lines.append("pub fn catalog_json() -> &'static str { CATALOG_JSON }")
    lines.append("")

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n".join(lines), encoding="utf-8")
    print(f"wrote {args.output} with {len(lines)} lines")


if __name__ == "__main__":
    main()
