#!/usr/bin/env python3
"""Collect Homebrew, Rust, and font license notices for a macOS Stickies bundle."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tarfile
import urllib.request
import zipfile


NOTICE_PREFIXES = (
    "license",
    "licence",
    "copying",
    "notice",
    "copyright",
    "patents",
    "unlicense",
)
SKIP_DIRS = {"bin", "sbin", "lib", "libexec", "include", "Frameworks"}


def run(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def find_cellar_owner(real_path, cellar_roots):
    for root in cellar_roots:
        try:
            rel = real_path.relative_to(root)
        except ValueError:
            continue
        if len(rel.parts) >= 2:
            return rel.parts[0], rel.parts[1], root / rel.parts[0] / rel.parts[1]
    return None


def collect_formula_notices(formula_dir):
    found = []
    for current, dirs, files in os.walk(formula_dir):
        cur_path = Path(current)
        if cur_path == formula_dir:
            dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS)
        else:
            dirs.sort()
        rel_dir = cur_path.relative_to(formula_dir)
        in_licenses_dir = any(part.lower() in ("licenses", "licences") for part in rel_dir.parts)
        for name in sorted(files):
            file_path = cur_path / name
            if not file_path.is_file() or file_path.is_symlink():
                continue
            if in_licenses_dir or name.lower().startswith(NOTICE_PREFIXES):
                found.append(file_path)
    return found


def is_unsafe_archive_path(raw_name):
    path = PurePosixPath(raw_name)
    return path.is_absolute() or ".." in path.parts or ":" in raw_name or "\\" in raw_name


def is_upstream_notice(path):
    parts = path.parts
    if len(parts) == 2 and parts[1].lower().startswith(NOTICE_PREFIXES):
        return True
    if len(parts) == 3 and parts[1].lower() in ("licenses", "licences"):
        return True
    return False


def fetch_upstream_notices(name, version, meta):
    stable = (meta.get("urls") or {}).get("stable") or {}
    url = stable.get("url") or ""
    checksum = stable.get("checksum") or ""
    if not url or not re.fullmatch(r"[0-9a-fA-F]{64}", checksum):
        raise RuntimeError(f"missing Homebrew-verified stable source URL/SHA-256 for {name} {version}")
    with urllib.request.urlopen(url, timeout=60) as response:
        data = response.read()
    actual = hashlib.sha256(data).hexdigest()
    if actual.lower() != checksum.lower():
        raise RuntimeError(
            f"SHA-256 mismatch for {name} {version} ({url}): expected {checksum}, got {actual}"
        )
    items = []
    if url.lower().endswith(".zip"):
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            for info in archive.infolist():
                if info.is_dir():
                    continue
                if ((info.external_attr >> 16) & 0o170000) == 0o120000:
                    continue
                path = PurePosixPath(info.filename)
                if not is_upstream_notice(path):
                    continue
                if is_unsafe_archive_path(info.filename):
                    raise RuntimeError(f"unsafe archive path in {url}: {info.filename}")
                rel = PurePosixPath(*path.parts[1:]).as_posix()
                items.append((rel, archive.read(info)))
    else:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:*") as archive:
            for member in archive:
                if not member.isfile():
                    continue
                path = PurePosixPath(member.name)
                if not is_upstream_notice(path):
                    continue
                if is_unsafe_archive_path(member.name):
                    raise RuntimeError(f"unsafe archive path in {url}: {member.name}")
                extracted = archive.extractfile(member)
                if extracted is None:
                    continue
                rel = PurePosixPath(*path.parts[1:]).as_posix()
                items.append((rel, extracted.read()))
    if not items:
        raise RuntimeError(f"no original notice files found in upstream archive {url}")
    items.sort(key=lambda pair: pair[0])
    provenance = (
        f"Formula: {name} {version}\n"
        f"Upstream source URL: {url}\n"
        f"Verified SHA-256: {actual}\n"
        "Original notice files were extracted directly from the Homebrew-verified upstream source archive.\n"
    ).encode("utf-8")
    items.append(("PROVENANCE.txt", provenance))
    return items


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo-root", required=True, type=Path)
    parser.add_argument("--manifest", required=True, type=Path)
    parser.add_argument("--cargo-target", default="aarch64-apple-darwin")
    parser.add_argument("--output-dir", required=True, type=Path)
    args = parser.parse_args()

    repo_root = args.repo_root.resolve()
    output_dir = args.output_dir.resolve()
    output_dir.mkdir(parents=True, exist_ok=True)

    brew_prefix = Path(run("brew", "--prefix"))
    cellar_roots = []
    for candidate in (brew_prefix / "Cellar", (brew_prefix / "Cellar").resolve()):
        if candidate not in cellar_roots and candidate.is_dir():
            cellar_roots.append(candidate)
    if not cellar_roots:
        raise RuntimeError(f"Homebrew Cellar directory not found under {brew_prefix}")

    formulas = {}
    unmapped = []
    for lineno, raw_line in enumerate(args.manifest.read_text(encoding="utf-8").splitlines(), 1):
        if not raw_line.strip():
            continue
        parts = raw_line.split("\t", 1)
        if len(parts) != 2:
            raise RuntimeError(f"Invalid manifest entry on line {lineno}: {raw_line}")
        bundled_rel, orig_abs = parts
        real_path = Path(os.path.realpath(orig_abs))
        owner = find_cellar_owner(real_path, cellar_roots)
        if owner is None:
            unmapped.append((bundled_rel, orig_abs, str(real_path)))
            continue
        name, version, formula_dir = owner
        formulas[(name, version)] = formula_dir

    if unmapped:
        details = "\n".join(
            f"  {rel} -> {orig} (realpath: {real})" for rel, orig, real in unmapped
        )
        raise RuntimeError(f"Unmapped bundled non-system files:\n{details}")

    sorted_keys = sorted(formulas)
    brew_info = {}
    if sorted_keys:
        formula_names = sorted({name for name, _ in sorted_keys})
        raw_info = run("brew", "info", "--json=v2", *formula_names)
        payload = json.loads(raw_info)
        for entry in payload.get("formulae", []):
            brew_info[entry["name"]] = entry

    licenses_root = output_dir / "Licenses" / "native"
    licenses_root.mkdir(parents=True, exist_ok=True)

    notice_groups = {}

    def record_notice(label, data):
        digest = hashlib.sha256(data).hexdigest()
        notice_groups.setdefault(digest, (data, []))[1].append(label)

    missing_native = []
    native_inventory = []
    for name, version in sorted_keys:
        formula_dir = formulas[(name, version)]
        meta = brew_info.get(name, {})
        notices = collect_formula_notices(formula_dir)
        dest_dir = licenses_root / f"{name}-{version}"
        if notices:
            for notice in notices:
                rel = notice.relative_to(formula_dir)
                dest = dest_dir / rel
                dest.parent.mkdir(parents=True, exist_ok=True)
                data = notice.read_bytes()
                dest.write_bytes(data)
                record_notice(f"native/{name}-{version}/{rel.as_posix()}", data)
        else:
            try:
                upstream_items = fetch_upstream_notices(name, version, meta)
            except Exception as exc:
                missing_native.append(f"{name} {version} ({formula_dir}): {exc}")
                continue
            for rel_posix, data in upstream_items:
                dest = dest_dir / rel_posix
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(data)
                record_notice(f"native/{name}-{version}/{rel_posix}", data)
            print(
                f"Fetched {len(upstream_items) - 1} verified upstream notice files "
                f"for {name} {version}."
            )
        license_expr = meta.get("license") or "unknown"
        homepage = meta.get("homepage") or ""
        stable_url = (meta.get("urls") or {}).get("stable", {}).get("url") or ""
        native_inventory.append(
            f"{name} {version}\n"
            f"  License: {license_expr}\n"
            f"  Homepage: {homepage}\n"
            f"  Source URL: {stable_url}"
        )

    if missing_native:
        details = "\n".join(f"  {item}" for item in missing_native)
        raise RuntimeError(f"Missing original notice files in Homebrew Cellar:\n{details}")

    # Collect enabled macOS Rust dependency notices.
    metadata = json.loads(
        run(
            "cargo",
            "metadata",
            "--frozen",
            "--format-version",
            "1",
            "--filter-platform",
            args.cargo_target,
            cwd=repo_root,
        )
    )
    tree = run(
        "cargo",
        "tree",
        "--frozen",
        "--target",
        args.cargo_target,
        "-e",
        "normal,build",
        "--prefix",
        "none",
        "--format",
        "{p}",
        cwd=repo_root,
    )
    selected = set()
    for line in tree.splitlines():
        tokens = line.split()
        if len(tokens) >= 2 and tokens[1].startswith("v"):
            selected.add((tokens[0], tokens[1].removeprefix("v")))

    rust_inventory = []
    missing_rust = []
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        key = (package["name"], package["version"])
        if key not in selected or package["source"] is None:
            continue
        if not package["source"].startswith("registry+"):
            raise RuntimeError(f"Dependency needs source/notice review: {key[0]} {key[1]}")
        crate_dir = Path(package["manifest_path"]).parent.resolve()
        notices = {
            p.resolve()
            for p in crate_dir.iterdir()
            if p.is_file() and p.name.lower().startswith(NOTICE_PREFIXES)
        }
        if package.get("license_file"):
            license_path = (crate_dir / package["license_file"]).resolve()
            if license_path.is_file():
                notices.add(license_path)
        if not notices:
            missing_rust.append(f"{key[0]} {key[1]}")
            continue
        for notice in sorted(notices):
            rel = notice.relative_to(crate_dir)
            record_notice(f"rust/{key[0]}-{key[1]}/{rel.as_posix()}", notice.read_bytes())
        rust_inventory.append(
            f"{key[0]} {key[1]} | {package.get('license') or 'unknown'} | {package.get('repository') or ''}"
        )

    if missing_rust:
        details = "\n".join(f"  {item}" for item in missing_rust)
        raise RuntimeError(f"Missing original Rust crate notice files:\n{details}")

    # Include bundled font licenses.
    fonts_dir = repo_root / "assets" / "fonts"
    for font_license in sorted(fonts_dir.glob("*-LICENSE.txt")):
        record_notice(f"fonts/{font_license.name}", font_license.read_bytes())

    out = bytearray()
    header = (
        "Third-party notices for Stickies (macOS arm64)\n"
        "\n"
        "Application license: MPL-2.0 (see Contents/Resources/LICENSE).\n"
        "Corresponding source for Stickies is distributed alongside this bundle\n"
        "and at https://github.com/0atxl/stickies.\n"
        "\n"
        "LGPL dynamic linking and relinking notice:\n"
        "This bundle dynamically links LGPL-licensed native libraries (such as GTK,\n"
        "GLib, Pango, Cairo, GdkPixbuf, libadwaita, and librsvg) stored as separate\n"
        "shared libraries under Contents/Frameworks/ and Contents/Resources/lib/.\n"
        "You may inspect, replace, or relink those libraries with compatible modified\n"
        "versions (for example, re-signing the bundle ad-hoc after replacement).\n"
        "Original notice files for each bundled Homebrew formula are copied under\n"
        "Contents/Resources/Licenses/native/, and upstream source URLs are listed below.\n"
        "\n"
        "Bundled Homebrew formulas:\n"
        + ("\n".join(native_inventory) if native_inventory else "  (none)")
        + "\n\n"
        f"Enabled Rust normal/build dependencies ({args.cargo_target}):\n"
        + "\n".join(rust_inventory)
        + "\n\n"
        "Full notice texts (byte-identical notices are shown once with all paths listed):\n"
    )
    out.extend(header.encode("utf-8"))
    for data, paths in notice_groups.values():
        out.extend(("\n" + "=" * 72 + "\n" + "\n".join(paths) + "\n\n").encode("utf-8"))
        out.extend(data)
        if not data.endswith(b"\n"):
            out.extend(b"\n")

    (output_dir / "THIRD_PARTY_NOTICES.txt").write_bytes(out)
    # Remove any empty directory if no native formulas existed.
    if not sorted_keys and licenses_root.exists():
        shutil.rmtree(licenses_root)
    print(
        f"Prepared notices for {len(sorted_keys)} native formulas and "
        f"{len(rust_inventory)} Rust dependencies ({len(notice_groups)} unique texts)."
    )


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(1)
