"""Stage only FileID's pinned, preselected offline starter models. Never access the network."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import tempfile


ROOT = Path(__file__).resolve().parents[2]
STARTER = {
    "clip_vitb32_image": "mobileclip/mobileclip_s2_image.onnx",
    "clip_vitb32_text": "clip_text/clip_text.onnx",
    "clip_bpe_vocab": "clip_text/vocab.json",
    "clip_bpe_merges": "clip_text/merges.txt",
    "ram_plus_model": "ram_plus/ram_plus.onnx",
    "ram_plus_tags": "ram_plus/ram_plus_tags.txt",
    "ram_plus_thresholds": "ram_plus/ram_plus_thresholds.txt",
    "bge_model": "bge_text/bge_small.onnx",
    "bge_vocab": "bge_text/vocab.txt",
    "qwen3vl4b_gguf": "vlm/qwen3-vl-4b/model.gguf",
    "qwen3vl4b_mmproj": "vlm/qwen3-vl-4b/mmproj.gguf",
}


def stage(source, destination, manifest):
    source = source.resolve(strict=True)
    destination = destination.resolve()
    if destination.exists() or destination.is_relative_to(source):
        raise ValueError("Choose a new Models directory outside the installed model store.")
    pins = {a["id"]: a for a in manifest["artifacts"]}
    destination.parent.mkdir(parents=True, exist_ok=True)
    receipt = []
    with tempfile.TemporaryDirectory(dir=destination.parent) as scratch:
        bundle = Path(scratch) / "Models"
        for key, relative in STARTER.items():
            pin = pins[key]
            if pin["license"] not in ("MIT", "Apache-2.0") or pin.get("termsRequired"):
                raise ValueError(f"Review license before bundling {key}")
            src = source / relative
            if not src.resolve(strict=True).is_relative_to(source) or not src.is_file():
                raise ValueError(f"Invalid local artifact for {key}")
            target = bundle / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, target)
            digest = hashlib.sha256()
            with target.open("rb") as stream:
                for data in iter(lambda: stream.read(4 * 1024 * 1024), b""):
                    digest.update(data)
            if digest.hexdigest() != pin["sha256"]:
                raise ValueError(f"Hash mismatch for {key}")
            entry = {k: pin[k] for k in ("id", "repo", "revision", "path", "license", "sha256")}
            receipt.append(dict(entry, file=relative, bytes=target.stat().st_size))
        (bundle / "OFFLINE-MODELS.json").write_text(json.dumps(receipt, indent=2)+"\n", encoding="utf-8")
        bundle.rename(destination)
    return receipt


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True, help="Verified FileID model store")
    parser.add_argument("--destination", type=Path, required=True, help="New Models directory beside FileIDEngine.exe")
    args = parser.parse_args()
    manifest = json.loads((ROOT / "shared/models/manifest.json").read_text(encoding="utf-8"))
    rows = stage(args.source, args.destination, manifest)
    print(f"Verified {len(rows)} files, {sum(r['bytes'] for r in rows):,} bytes")
