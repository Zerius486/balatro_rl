"""Lua 差分工具共用的数据编码与文件输出 helpers。"""

from __future__ import annotations

import json
from pathlib import Path


def edition_name(value) -> str:
    """把 Lua Card 或 edition 表转换为统一的英文版本名。"""

    try:
        edition = value.edition
    except AttributeError:
        edition = value
    if edition is None:
        edition = value
    if edition is None:
        return "None"
    for key, name in {
        "negative": "Negative",
        "polychrome": "Polychrome",
        "holo": "Holographic",
        "foil": "Foil",
    }.items():
        if edition[key]:
            return name
    return "None"


def write_json(path: Path, value) -> None:
    """黄金向量是机器数据，使用紧凑 JSON 减少仓库体积。"""

    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        json.dumps(value, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )
