"""审计内容目录完整性和 Rust/Python 源码中的内容覆盖。"""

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


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--catalog", type=Path, default=Path("crates/balatro_core/data/content.json")
    )
    parser.add_argument("--root", type=Path, default=Path("."))
    args = parser.parse_args()
    catalog = json.loads(args.catalog.read_text(encoding="utf-8"))
    source = "\n".join(
        path.read_text(encoding="utf-8")
        for path in (args.root / "crates/balatro_core/src").glob("*.rs")
    )
    report = {}
    groups = [
        ("jokers", "j_", "JokerKind"),
        ("consumables", "c_", "ConsumableKind"),
        ("vouchers", "v_", "VoucherKind"),
        ("decks", "b_", "DeckKind"),
        ("tags", "tag_", "TagKind"),
        ("booster_packs", "booster_", "BoosterKind"),
        ("blinds", "bl_", "BossId"),
    ]
    for key, prefix, enum in groups:
        items = catalog[key]
        if key == "blinds":
            items = [item for item in items if item["id"] not in {"bl_small", "bl_big"}]
        if key == "consumables":
            tarot = [item for item in items if item.get("set") == "Tarot"]
            spectral = [item for item in items if item.get("set") == "Spectral"]
            tarot_variants = {variant_name(item["id"], prefix) for item in tarot}
            spectral_variants = {variant_name(item["id"], prefix) for item in spectral}
            tarot_mentioned = set(re.findall(r"TarotKind::([A-Za-z0-9_]+)", source))
            spectral_mentioned = set(re.findall(r"SpectralKind::([A-Za-z0-9_]+)", source))
            missing = sorted(
                (tarot_variants - tarot_mentioned) | (spectral_variants - spectral_mentioned)
            )
            if "ConsumableKind::Planet" not in source:
                missing.append("Planet")
            report[key] = {
                "cataloged": len(items),
                "mentioned": len(items) - len(missing),
                "missing": missing,
            }
            continue
        variants = {variant_name(item["id"], prefix) for item in items}
        mentioned = set(re.findall(rf"{enum}::([A-Za-z0-9_]+)", source))
        missing = sorted(variants - mentioned)
        report[key] = {
            "cataloged": len(items),
            "mentioned": len(variants & mentioned),
            "missing": missing,
        }
    report["modifiers"] = {
        key: len(catalog[key]) for key in ["enhancements", "editions", "seals", "stickers"]
    }
    print(json.dumps(report, ensure_ascii=False, indent=2))
    if any(
        item["missing"] for item in report.values() if isinstance(item, dict) and "missing" in item
    ):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
