#!/usr/bin/env python3
"""
Downloads the parts of Dendri's voice too large for git, and builds its voice packs.

Everything comes from assets/voice/voice.toml: the Kokoro model and ONNX Runtime are
downloaded, checked against their SHA-256 and put in the voice folder; with --packs,
each voice pack is rebuilt by blending Kokoro's stock voices as voice.toml says.
Only the Python standard library is used, so CI needs nothing installed.

    python tools/voice/fetch.py                 # into assets/voice, for this system
    python tools/voice/fetch.py --os windows --into dist/voice
    python tools/voice/fetch.py --packs         # rebuild the voice packs
"""

import argparse
import hashlib
import io
import shutil
import struct
import sys
import tarfile
import tomllib
import urllib.request
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
ASSETS = REPO / "assets" / "voice"
# Files from the repository that the voice folder needs at run time.
SHIPPED = ("voice.toml", "us_gold.json", "us_silver.json", "vocab.json", "NOTICE.md")
# The name ONNX Runtime's license is saved under in the voice folder.
RUNTIME_LICENSE = "onnxruntime-LICENSE.txt"
# How large a numpy header length field is, in each .npy format version.
NPY_HEADER_LENGTH = {1: "<H", 2: "<I", 3: "<I"}


def download(url: str, sha256: str, cache: Path) -> bytes:
    """Fetches a file once into the cache and refuses it if its hash differs."""
    cache.mkdir(parents=True, exist_ok=True)
    cached = cache / sha256
    if cached.is_file():
        data = cached.read_bytes()
    else:
        print(f"downloading {url}", flush=True)
        with urllib.request.urlopen(url, timeout=600) as response:
            data = response.read()
    found = hashlib.sha256(data).hexdigest()
    if found != sha256:
        sys.exit(f"{url} has SHA-256 {found}, expected {sha256}")
    cached.write_bytes(data)
    return data


def runtime_files(archive: bytes, url: str, members: list[str]) -> list[bytes]:
    """The listed members of a .zip or .tgz archive, in order."""
    if url.endswith(".zip"):
        with zipfile.ZipFile(io.BytesIO(archive)) as zipped:
            return [zipped.read(member) for member in members]
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as tarred:
        found = []
        for member in members:
            extracted = tarred.extractfile(member)
            if extracted is None:
                sys.exit(f"{member} is not a file in {url}")
            found.append(extracted.read())
        return found


def read_npy(data: bytes) -> tuple[tuple[int, ...], list[float]]:
    """Reads a little-endian float32 array from .npy bytes."""
    if data[:6] != b"\x93NUMPY":
        sys.exit("a voice in the style file is not a numpy array")
    version = data[6]
    length_format = NPY_HEADER_LENGTH[version]
    length_size = struct.calcsize(length_format)
    (header_length,) = struct.unpack_from(length_format, data, 8)
    header_start = 8 + length_size
    header = data[header_start : header_start + header_length].decode("latin1")
    if "'<f4'" not in header or "'fortran_order': False" not in header:
        sys.exit(f"unexpected voice layout: {header}")
    shape_text = header.split("'shape':")[1].split(")")[0].strip(" (")
    shape = tuple(int(part) for part in shape_text.split(",") if part.strip())
    count = 1
    for size in shape:
        count *= size
    body = data[header_start + header_length :]
    return shape, list(struct.unpack_from(f"<{count}f", body))


def build_packs(config: dict, cache: Path) -> None:
    styles = download(config["styles"]["url"], config["styles"]["sha256"], cache)
    with zipfile.ZipFile(io.BytesIO(styles)) as voices:
        for voice in config["voices"]:
            blended = None
            for part in voice["blend"]:
                shape, values = read_npy(voices.read(f"{part['voice']}.npy"))
                weighted = [value * part["weight"] for value in values]
                blended = weighted if blended is None else [a + b for a, b in zip(blended, weighted)]
            (ASSETS / voice["file"]).write_bytes(struct.pack(f"<{len(blended)}f", *blended))
            print(f"built {voice['file']} from {len(voice['blend'])} voices, shape {shape}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--os", choices=["windows", "linux"], default="windows" if sys.platform == "win32" else "linux")
    parser.add_argument("--into", type=Path, default=ASSETS, help="the voice folder to fill")
    parser.add_argument("--cache", type=Path, default=ASSETS / "downloads")
    parser.add_argument("--packs", action="store_true", help="rebuild the voice packs in assets/voice")
    args = parser.parse_args()

    config = tomllib.loads((ASSETS / "voice.toml").read_text(encoding="utf-8"))
    if args.packs:
        build_packs(config, args.cache)
        return

    into = args.into.resolve()
    into.mkdir(parents=True, exist_ok=True)
    model = config["model"]
    (into / model["file"]).write_bytes(download(model["url"], model["sha256"], args.cache))
    runtime = config["runtime"][args.os]
    archive = download(runtime["url"], runtime["sha256"], args.cache)
    members = [*runtime["files"], runtime["license"]]
    names = [runtime["library"], *(Path(member).name for member in runtime["files"][1:]), RUNTIME_LICENSE]
    for name, data in zip(names, runtime_files(archive, runtime["url"], members)):
        (into / name).write_bytes(data)
    if into != ASSETS.resolve():
        for name in [*SHIPPED, *(voice["file"] for voice in config["voices"])]:
            shutil.copyfile(ASSETS / name, into / name)
    print(f"Dendri's voice is in {into}")


if __name__ == "__main__":
    main()
