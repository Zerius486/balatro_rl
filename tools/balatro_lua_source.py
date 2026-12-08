"""解析 Balatro 源码目录或本机 LÖVE 可执行文件，为 Lua oracle 提供源码。"""

from __future__ import annotations

import hashlib
import re
import tempfile
import zipfile
from pathlib import Path


def _executable_digest(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def materialize_reference(reference: Path) -> Path:
    """返回包含官方 Lua 源码的目录。

    Windows Balatro.exe 是带 ZIP 尾部的 LÖVE 程序；只把 `.lua` 文件解包到系统临时目录，
    避免把商业素材复制进项目。
    """

    reference = Path(reference)
    if reference.is_dir():
        return reference
    if not reference.is_file():
        raise FileNotFoundError(reference)
    if not zipfile.is_zipfile(reference):
        raise ValueError(f"not a Balatro source directory or LÖVE executable: {reference}")

    digest = _executable_digest(reference)
    target = Path(tempfile.gettempdir()) / f"balatro_rl_lua_{digest[:20]}"
    marker = target / ".source-sha256"
    if marker.exists() and marker.read_text(encoding="ascii").strip() == digest:
        return target

    target.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(reference) as archive:
        for info in archive.infolist():
            if not info.filename.endswith(".lua"):
                continue
            destination = target / info.filename
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(archive.read(info))
    marker.write_text(digest + "\n", encoding="ascii")
    return target


def detect_version(reference: Path) -> str | None:
    """从 globals.lua 读取 Balatro 版本号。"""
    globals_lua = Path(reference) / "globals.lua"
    if not globals_lua.exists():
        return None
    match = re.search(r"VERSION\s*=\s*['\"]([^'\"]+)['\"]", globals_lua.read_text(encoding="utf-8"))
    return match.group(1) if match else None
