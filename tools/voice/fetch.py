#!/usr/bin/env python3
"""
Downloads the parts of Dendri's voice too large for git, and builds its voice packs.

Everything comes from assets/voice/voice.toml: the Kokoro model, the Whisper model and
ONNX Runtime are downloaded, checked against their SHA-256 and put in the voice folder;
with --packs, each voice pack is rebuilt by blending Kokoro's stock voices as voice.toml
says. Packing the Kokoro model and storing Whisper's word table at half precision need the
onnx package pinned in tools/voice/requirements.txt; everything else uses only the Python
standard library.

    python tools/voice/fetch.py                 # into assets/voice, for this system
    python tools/voice/fetch.py --os windows --into dist/voice
    python tools/voice/fetch.py --packs         # rebuild the voice packs
    python tools/voice/fetch.py --larger-hearing dist   # Whisper small, for a release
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
# Weights with fewer numbers than this stay as they are: packing them saves nothing.
SMALLEST_PACKED = 4096
# Which axis a weight's channels are on, for each kind of step that uses it.
CHANNEL_AXES = {"Conv": 0, "ConvTranspose": 1, "Gemm": 0, "Gather": 0, "MatMul": -1}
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


def hearing_files(config: dict, cache: Path, into: Path) -> None:
    """Whisper's encoder, tokens and decoder, the decoder's word table at half precision."""
    hearing = config["hearing"]
    archive = download(hearing["url"], hearing["sha256"], cache)
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:bz2") as tarred:
        def member(name: str) -> bytes:
            extracted = tarred.extractfile(name)
            if extracted is None:
                sys.exit(f"{name} is not a file in {hearing['url']}")
            return extracted.read()

        (into / hearing["encoder"]).write_bytes(member(hearing["encoder_member"]))
        (into / hearing["tokens"]).write_bytes(member(hearing["tokens_member"]))
        decoder = half_precision(member(hearing["decoder_member"]), hearing["half_precision"])
    found = hashlib.sha256(decoder).hexdigest()
    if found != hearing["decoder_sha256"]:
        sys.exit(f"the shrunk Whisper decoder has SHA-256 {found}, expected {hearing['decoder_sha256']}")
    (into / hearing["decoder"]).write_bytes(decoder)


def larger_hearing_files(config: dict, cache: Path, into: Path) -> None:
    """Whisper small's encoder and decoder as they are in the archive, for Dendri to download."""
    larger = config["hearing"]["larger"]
    archive = download(larger["url"], larger["sha256"], cache)
    into.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:bz2") as tarred:
        for part in ("encoder", "decoder"):
            extracted = tarred.extractfile(larger[f"{part}_member"])
            if extracted is None:
                sys.exit(f"{larger[f'{part}_member']} is not a file in {larger['url']}")
            data = extracted.read()
            found = hashlib.sha256(data).hexdigest()
            if found != larger[f"{part}_sha256"] or len(data) != larger[f"{part}_bytes"]:
                sys.exit(f"Whisper small's {part} has SHA-256 {found}, expected {larger[f'{part}_sha256']}")
            (into / larger[part]).write_bytes(data)
    print(f"Whisper small is in {into}")


def voice_model(config: dict, cache: Path) -> bytes:
    """The Kokoro model with its weights packed, checked against the SHA-256 it should have."""
    model = config["model"]
    packed = pack_weights(download(model["url"], model["sha256"], cache))
    found = hashlib.sha256(packed).hexdigest()
    if found != model["packed_sha256"]:
        sys.exit(f"the packed Kokoro model has SHA-256 {found}, expected {model['packed_sha256']}")
    return packed


def pack_weights(model: bytes) -> bytes:
    """Stores a model's large weights in 8 bits a number, each channel with a scale of its
    own, and the few that are not split into channels at half precision. Loading the model
    turns both back into full numbers, so only the file is smaller."""
    import numpy
    import onnx
    from onnx import helper, numpy_helper

    graph = onnx.load_from_string(model)
    weights = {tensor.name: tensor for tensor in graph.graph.initializer}
    uses = {}
    for node in graph.graph.node:
        for name in node.input:
            if name in weights:
                uses.setdefault(name, set()).add(node.op_type)
    unpack = []
    for name, tensor in weights.items():
        if tensor.data_type != onnx.TensorProto.FLOAT or numpy.prod(tensor.dims) < SMALLEST_PACKED:
            continue
        values = numpy_helper.to_array(tensor)
        channel = channel_axis(uses.get(name, set()), values.ndim)
        graph.graph.initializer.remove(tensor)
        if channel is None:
            half = numpy_helper.from_array(values.astype(numpy.float16), f"{name}.half")
            graph.graph.initializer.append(half)
            unpack.append(helper.make_node("Cast", [half.name], [name], to=onnx.TensorProto.FLOAT))
            continue
        others = tuple(axis for axis in range(values.ndim) if axis != channel)
        scale = numpy.abs(values).max(axis=others, keepdims=True) / numpy.float32(127)
        scale[scale == 0] = 1
        packed = numpy.rint(values / scale).astype(numpy.int8)
        graph.graph.initializer.append(numpy_helper.from_array(packed, f"{name}.packed"))
        graph.graph.initializer.append(numpy_helper.from_array(scale.reshape(-1), f"{name}.scale"))
        inputs = [f"{name}.packed", f"{name}.scale"]
        unpack.append(helper.make_node("DequantizeLinear", inputs, [name], axis=channel))
    for at, node in enumerate(unpack):
        graph.graph.node.insert(at, node)
    return graph.SerializeToString()


def channel_axis(uses: set[str], dimensions: int) -> int | None:
    """The axis a weight's channels are on, or None when it is not split into channels."""
    if len(uses) != 1 or dimensions < 2:
        return None
    axis = CHANNEL_AXES.get(next(iter(uses)))
    return None if axis is None else axis % dimensions


def half_precision(model: bytes, weight: str) -> bytes:
    """Stores one weight of an ONNX model at half precision, cast back to full on load."""
    import numpy
    import onnx
    from onnx import helper, numpy_helper

    graph = onnx.load_from_string(model)
    full = next(tensor for tensor in graph.graph.initializer if tensor.name == weight)
    half = numpy_helper.from_array(numpy_helper.to_array(full).astype(numpy.float16), f"{weight}.half")
    graph.graph.initializer.remove(full)
    graph.graph.initializer.append(half)
    graph.graph.node.insert(0, helper.make_node("Cast", [f"{weight}.half"], [weight], to=onnx.TensorProto.FLOAT))
    return graph.SerializeToString()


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
    parser.add_argument("--larger-hearing", type=Path, help="put Whisper small's files in this folder")
    args = parser.parse_args()

    config = tomllib.loads((ASSETS / "voice.toml").read_text(encoding="utf-8"))
    if args.packs:
        build_packs(config, args.cache)
        return
    if args.larger_hearing:
        larger_hearing_files(config, args.cache, args.larger_hearing.resolve())
        return

    into = args.into.resolve()
    into.mkdir(parents=True, exist_ok=True)
    model = config["model"]
    (into / model["file"]).write_bytes(voice_model(config, args.cache))
    runtime = config["runtime"][args.os]
    archive = download(runtime["url"], runtime["sha256"], args.cache)
    members = [*runtime["files"], runtime["license"]]
    names = [runtime["library"], *(Path(member).name for member in runtime["files"][1:]), RUNTIME_LICENSE]
    for name, data in zip(names, runtime_files(archive, runtime["url"], members)):
        (into / name).write_bytes(data)
    hearing_files(config, args.cache, into)
    if into != ASSETS.resolve():
        for name in [*SHIPPED, *(voice["file"] for voice in config["voices"])]:
            shutil.copyfile(ASSETS / name, into / name)
    print(f"Dendri's voice is in {into}")


if __name__ == "__main__":
    main()
