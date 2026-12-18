"""Build a versioned Colab release from one clean Git commit."""

import argparse
import hashlib
import io
import json
import os
import shutil
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FILES = (
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "pyproject.toml",
    "uv.lock",
    "README.md",
    "configs/train.yaml",
)
TEMPLATE = "notebooks/colab_train.ipynb"


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def package():
    if git("status", "--porcelain"):
        raise SystemExit("Commit or stash changes before packaging")
    rev = git("rev-parse", "HEAD").decode().strip()
    dest = ROOT / "dist" / rev
    dest.mkdir(parents=True, exist_ok=True)
    archive = git(
        "-c",
        "core.autocrlf=false",
        "archive",
        "--format=zip",
        rev,
        *FILES,
        "crates",
        "python",
        "tests",
        TEMPLATE,
    )
    with zipfile.ZipFile(io.BytesIO(archive)) as src:
        notebook = json.loads(src.read(TEMPLATE))
        with zipfile.ZipFile(dest / "balatro_rl.zip", "w") as out:
            for name in sorted(src.namelist()):
                if name in FILES or name.endswith((".rs", ".toml", ".json", ".py", "py.typed")):
                    entry = zipfile.ZipInfo(name)
                    entry.create_system = 3  # Unix metadata on every build host
                    out.writestr(entry, src.read(name), zipfile.ZIP_DEFLATED)
    digest = hashlib.sha256((dest / "balatro_rl.zip").read_bytes()).hexdigest()
    replacements = {
        "SRC": f'SRC = ROOT / "releases/{rev}/balatro_rl.zip"',
        "SHA": f'SHA = "{digest}"',
    }
    for cell in notebook["cells"]:
        if cell["cell_type"] != "code":
            continue
        for i, line in enumerate(cell["source"]):
            key, sep, _ = line.partition(" = ")
            if sep and key in replacements:
                cell["source"][i] = replacements.pop(key) + "\n"
        compile("".join(cell["source"]), TEMPLATE, "exec")
    if replacements:
        raise ValueError("Missing source or checksum assignment in notebook")
    (dest / Path(TEMPLATE).name).write_text(
        json.dumps(notebook, ensure_ascii=False, indent=1) + "\n", encoding="utf-8", newline="\n"
    )
    print(dest, digest)
    return dest


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--deploy", action="store_true")
    args = parser.parse_args()
    dest = package()
    if args.deploy:
        drive = os.environ.get("DRIVE_ROOT")
        if not drive or not Path(drive).is_dir():
            raise SystemExit("Set DRIVE_ROOT to the mounted MyDrive/balatro_rl directory")
        target = Path(drive) / "releases" / dest.name
        target.mkdir(parents=True, exist_ok=False)
        for filename in ("balatro_rl.zip", Path(TEMPLATE).name):
            shutil.copyfile(dest / filename, target / filename)
            if (target / filename).read_bytes() != (dest / filename).read_bytes():
                raise OSError(f"Copy failed: {filename}")
        print(target)
