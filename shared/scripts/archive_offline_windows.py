"""Package a fresh FileID Windows stage and verify every ZIP64 entry before publishing."""
import argparse
import hashlib
import os
from pathlib import Path
import stat
import struct
import tempfile
import zipfile


APP_ICON = Path(__file__).resolve().parents[2] / "platforms/windows/src/FileID.App/Assets/FileID.ico"


def check_app_icon(icon: Path, executable: Path) -> None:
    """Check that the packaged ICO and the app host carry every original resolution."""
    source = APP_ICON.read_bytes()
    if icon.read_bytes() != source:
        raise ValueError("Staged FileID.ico differs from the Windows application icon.")
    if len(source) < 6:
        raise ValueError("Missing FileID icon header.")
    reserved, kind, count = struct.unpack_from("<HHH", source)
    if reserved or kind != 1 or len(source) < 6 + 16 * count:
        raise ValueError("Invalid FileID icon directory.")
    host = executable.read_bytes()
    sizes = set()
    for index in range(count):
        w, h, _, _, _, bits, length, offset = struct.unpack_from("<BBBBHHII", source, 6 + 16 * index)
        size = w or 256
        if w != h or bits != 32 or not length or offset < 6 + count * 16 or offset + length > len(source):
            raise ValueError(f"Invalid {size}px FileID icon frame.")
        if source[offset:offset+length] not in host:
            raise ValueError(f"FileID.exe is missing the {size}px application icon.")
        sizes.add(size)
    if not {16, 20, 24, 32, 40, 48, 64, 96, 128, 256}.issubset(sizes):
        raise ValueError("FileID icon lacks required desktop scaling sizes.")


def archive(stage: Path, output: Path) -> str:
    stage = stage.resolve(strict=True)
    output = output.absolute()
    checksum = output.with_name(output.name + ".sha256")
    if output.suffix.lower() != ".zip" or output.resolve().is_relative_to(stage):
        raise ValueError("Choose a .zip outside the application stage.")
    if output.exists() or checksum.exists():
        raise FileExistsError("Choose a new archive and checksum name.")
    required = {"FileID.exe", "FileIDEngine.exe", "LICENSE.txt", "THIRD_PARTY_NOTICES.txt",
                "coreclr.dll", "Microsoft.UI.Xaml.dll", "Assets/FileID.ico"}
    required = {name.casefold() for name in required}
    files = []
    names = set()
    for item in sorted(stage.rglob("*")):
        info = item.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f"Link in stage: {item.name}")
        if stat.S_ISDIR(info.st_mode):
            continue
        if not stat.S_ISREG(info.st_mode) or item.suffix.lower() in {
            ".pdb", ".sqlite", ".sqlite-shm", ".sqlite-wal", ".db", ".log", ".jsonl", ".dmp"
        }:
            raise ValueError(f"Unexpected file in stage: {item.name}")
        name = item.relative_to(stage).as_posix().casefold()
        if name in names:
            raise ValueError(f"Duplicate Windows filename: {item.name}")
        names.add(name)
        required.discard(name)
        files.append(item)
    if required:
        raise ValueError(f"Incomplete stage, missing {sorted(required)}")
    by_name = {item.relative_to(stage).as_posix().casefold(): item for item in files}
    check_app_icon(by_name["assets/fileid.ico"], by_name["fileid.exe"])
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        result = Path(tmp) / output.name
        with zipfile.ZipFile(result, "x", allowZip64=True) as z:
            for item in files:
                mode = zipfile.ZIP_STORED if item.stat().st_size > 100_000_000 else zipfile.ZIP_DEFLATED
                z.write(item, item.relative_to(stage.parent), compress_type=mode, compresslevel=1)
        with zipfile.ZipFile(result) as z:
            if len(z.infolist()) != len(files) or z.testzip() is not None:
                raise ValueError("Archive integrity check failed.")
        digest = hashlib.sha256()
        with result.open("rb") as stream:
            for block in iter(lambda: stream.read(4 * 1024 * 1024), b""):
                digest.update(block)
        receipt = Path(tmp) / checksum.name
        receipt.write_text(f"{digest.hexdigest()}  {output.name}\n", encoding="utf-8")
        # Hard links publish complete files without overwriting another build.
        os.link(result, output)
        try:
            os.link(receipt, checksum)
        except OSError:
            if result.samefile(output):
                output.unlink()
            raise
    return digest.hexdigest()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    print(archive(args.stage, args.output))
