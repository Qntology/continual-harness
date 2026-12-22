#!/usr/bin/env python3
"""Apply the user-supplied `Pokemon Red GBC.zip` IPS patch to a clean US ROM.

The zip that was handed over for the Pokemon Red benchmark contains
`Pokemon Red GBC/pokered.ips` and a README -- it is a colourisation IPS
patch, not a playable ROM.  This tool applies that patch to a clean US
Pokemon Red (or Blue) ROM the user already owns, producing the
`PokemonRed-GBC/pokered.gbc` file the Python server and the Rust Red
benchmark expect.

Usage:
    python tools/apply_red_ips.py --rom "C:/path/to/clean-pokemon-red.gb"
    python tools/apply_red_ips.py --rom clean.gb --ips "Pokemon Red GBC.zip" \
        --out PokemonRed-GBC/pokered.gbc

The tool never downloads a ROM.  It only reads the local ROM + patch files.
"""

from __future__ import annotations

import argparse
import hashlib
import io
import pathlib
import sys
import zipfile

REPO = pathlib.Path(__file__).resolve().parents[1]
DEFAULT_IPS = REPO / "Pokemon Red GBC.zip"
DEFAULT_OUT = REPO / "PokemonRed-GBC" / "pokered.gbc"

EXPECTED_ROM_SIZE = 1024 * 1024  # 1 MiB US Pokemon Red/Blue


def _load_ips_bytes(path: pathlib.Path) -> tuple[bytes, str]:
    """Return (ips_bytes, origin_description). Accepts .ips or a .zip holding it."""
    if path.suffix.lower() == ".zip":
        with zipfile.ZipFile(path) as zf:
            names = [n for n in zf.namelist() if n.lower().endswith(".ips")]
            if not names:
                raise SystemExit(f"no .ips member found inside {path}")
            return zf.read(names[0]), f"{path}::{names[0]}"
    return path.read_bytes(), str(path)


def apply_ips(rom: bytes, ips: bytes) -> bytes:
    """Return the patched ROM. Standard IPS (32-bit truncation footer supported)."""
    if not ips.startswith(b"PATCH"):
        raise ValueError("not an IPS file (missing PATCH header)")
    out = bytearray(rom)
    i = 5
    n = len(ips)
    records = 0
    while True:
        if i + 3 > n:
            raise ValueError("truncated IPS: missing EOF marker")
        offset = int.from_bytes(ips[i : i + 3], "big")
        i += 3
        if offset == 0x454F46:  # "EOF"
            break
        if i + 2 > n:
            raise ValueError("truncated IPS record size")
        size = int.from_bytes(ips[i : i + 2], "big")
        i += 2
        if size == 0:
            if i + 3 > n:
                raise ValueError("truncated IPS RLE record")
            rle_size = int.from_bytes(ips[i : i + 2], "big")
            value = ips[i + 2]
            i += 3
            end = offset + rle_size
            if end > len(out):
                out.extend(b"\x00" * (end - len(out)))
            out[offset:end] = bytes([value]) * rle_size
        else:
            if i + size > n:
                raise ValueError("truncated IPS data record")
            end = offset + size
            if end > len(out):
                out.extend(b"\x00" * (end - len(out)))
            out[offset:end] = ips[i : i + size]
            i += size
        records += 1
    # Optional 3-byte truncate length after EOF (not an error if absent).
    if i + 3 <= n:
        trunc = int.from_bytes(ips[i : i + 3], "big")
        if 0 < trunc < len(out):
            del out[trunc:]
    print(f"[ips] applied {records} records -> {len(out)} bytes")
    return bytes(out)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--rom", required=True, help="clean US Pokemon Red/Blue ROM (.gb)")
    ap.add_argument("--ips", default=str(DEFAULT_IPS), help="IPS file or zip containing it")
    ap.add_argument("--out", default=str(DEFAULT_OUT), help="output ROM path")
    args = ap.parse_args(argv)

    rom_path = pathlib.Path(args.rom).expanduser()
    ips_path = pathlib.Path(args.ips).expanduser()
    out_path = pathlib.Path(args.out).expanduser()

    if not rom_path.is_file():
        print(f"error: clean ROM not found: {rom_path}", file=sys.stderr)
        return 2
    if not ips_path.is_file():
        print(f"error: IPS patch not found: {ips_path}", file=sys.stderr)
        return 2

    rom = rom_path.read_bytes()
    if len(rom) != EXPECTED_ROM_SIZE:
        print(
            f"warning: ROM is {len(rom)} bytes, expected {EXPECTED_ROM_SIZE} "
            "for a US Pokemon Red/Blue ROM",
            file=sys.stderr,
        )
    title = rom[0x134:0x144].split(b"\x00")[0].decode("ascii", "replace")
    print(f"[rom] {rom_path} ({len(rom)} bytes, title={title!r})")

    ips, origin = _load_ips_bytes(ips_path)
    print(f"[ips] {origin} ({len(ips)} bytes)")
    patched = apply_ips(rom, ips)

    out_path.parent.mkdir(parents=True, exist_ok=True)
    if out_path.exists() and out_path.read_bytes() == patched:
        print(f"[out] already up to date: {out_path}")
    else:
        out_path.write_bytes(patched)
        print(f"[out] wrote {out_path}")

    print(f"[out] size={len(patched)} sha256={hashlib.sha256(patched).hexdigest()}")
    print(
        "[next] start the Red server and run the Rust benchmark:\n"
        "  python tools/run_red_benchmark.py"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
