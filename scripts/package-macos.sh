#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
    echo "Build the macOS bundle on an Apple Silicon Mac." >&2
    exit 1
fi

export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
export CARGO_TARGET="${CARGO_TARGET:-aarch64-apple-darwin}"

version="$(python3 - <<'PY'
import tomllib
with open("Cargo.toml", "rb") as f:
    print(tomllib.load(f)["package"]["version"])
PY
)"
brew_prefix="$(brew --prefix)"
out_dir="${1:-$PWD/dist/macos}"
mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"

app="$out_dir/Stickies.app"
contents="$app/Contents"
frameworks="$contents/Frameworks"
resources="$contents/Resources"
schemas_dir="$resources/share/glib-2.0/schemas"
icons_dir="$resources/share/icons"
pixbuf_dir="$resources/lib/gdk-pixbuf-2.0"
loaders_dir="$pixbuf_dir/loaders"

tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/stickies-macos-pkg.XXXXXX")"
trap 'rm -rf "$tmp_dir"' EXIT

rm -rf "$app" "$out_dir/Stickies-arm64.zip" "$out_dir/stickies-macos-source.zip" "$out_dir/SHA256SUMS"

pkg-config --modversion gtk4 libadwaita-1 pango gdk-pixbuf-2.0
cargo build --release --locked --bin stickies-macos

mkdir -p "$contents/MacOS" "$frameworks" "$resources/Fonts" "$schemas_dir" "$icons_dir" "$loaders_dir"

sed "s/@VERSION@/$version/g" packaging/macos/Info.plist.in > "$contents/Info.plist"
cp "$CARGO_TARGET_DIR/release/stickies-macos" "$contents/MacOS/Stickies"
chmod 0755 "$contents/MacOS/Stickies"
cp LICENSE "$resources/LICENSE"
cp packaging/macos.md "$resources/README.md"
cp assets/fonts/*.ttf assets/fonts/*-LICENSE.txt "$resources/Fonts/"

# Generate AppIcon.icns from the approved PNG.
iconset="$tmp_dir/AppIcon.iconset"
mkdir -p "$iconset"
src_icon="data/dev.stickies.Stickies.png"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$src_icon" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$src_icon" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$resources/AppIcon.icns"

manifest="$tmp_dir/bundled-manifest.tsv"
: > "$manifest"

# Compile minimal GTK4 schemas.
schema_stage="$tmp_dir/schemas"
mkdir -p "$schema_stage"
shopt -s nullglob
gtk_schemas=("$brew_prefix"/share/glib-2.0/schemas/org.gtk.*.gschema.xml)
shopt -u nullglob
if [[ ${#gtk_schemas[@]} -eq 0 ]]; then
    echo "No org.gtk.*.gschema.xml files found under $brew_prefix/share/glib-2.0/schemas" >&2
    exit 1
fi
for schema in "${gtk_schemas[@]}"; do
    cp "$schema" "$schema_stage/"
    printf 'Contents/Resources/share/glib-2.0/schemas/%s\t%s\n' "$(basename "$schema")" "$schema" >> "$manifest"
done
glib-compile-schemas "$schema_stage" --targetdir="$schemas_dir"
test -s "$schemas_dir/gschemas.compiled"

# Copy minimal Adwaita and hicolor icon themes.
adwaita_src="$brew_prefix/share/icons/Adwaita"
if [[ -d "$adwaita_src" ]]; then
    mkdir -p "$icons_dir/Adwaita"
    for item in index.theme symbolic scalable cursors; do
        if [[ -e "$adwaita_src/$item" ]]; then
            cp -RL "$adwaita_src/$item" "$icons_dir/Adwaita/"
        fi
    done
    if [[ -f "$adwaita_src/index.theme" ]]; then
        printf 'Contents/Resources/share/icons/Adwaita/index.theme\t%s\n' "$adwaita_src/index.theme" >> "$manifest"
    fi
fi
hicolor_index="$brew_prefix/share/icons/hicolor/index.theme"
if [[ -f "$hicolor_index" ]]; then
    mkdir -p "$icons_dir/hicolor"
    cp "$hicolor_index" "$icons_dir/hicolor/index.theme"
    printf 'Contents/Resources/share/icons/hicolor/index.theme\t%s\n' "$hicolor_index" >> "$manifest"
fi

# Copy the SVG GdkPixbuf loader and generate loaders.cache.in before rewriting dylib paths.
moduledir="$(pkg-config --variable=gdk_pixbuf_moduledir gdk-pixbuf-2.0)"
shopt -s nullglob
svg_loaders=("$moduledir"/*svg*.so)
shopt -u nullglob
if [[ ${#svg_loaders[@]} -eq 0 ]]; then
    echo "No SVG GdkPixbuf loader found under $moduledir" >&2
    exit 1
fi
svg_loader_orig="${svg_loaders[0]}"
svg_loader_name="$(basename "$svg_loader_orig")"
svg_loader_dst="$loaders_dir/$svg_loader_name"
cp "$svg_loader_orig" "$svg_loader_dst"
chmod 0644 "$svg_loader_dst"
printf 'Contents/Resources/lib/gdk-pixbuf-2.0/loaders/%s\t%s\n' "$svg_loader_name" "$svg_loader_orig" >> "$manifest"

if command -v gdk-pixbuf-query-loaders >/dev/null 2>&1; then
    query_loaders="gdk-pixbuf-query-loaders"
else
    query_loaders="$brew_prefix/bin/gdk-pixbuf-query-loaders"
fi
"$query_loaders" "$svg_loader_orig" > "$tmp_dir/loaders.cache.raw"
python3 - "$tmp_dir/loaders.cache.raw" "$pixbuf_dir/loaders.cache.in" "$svg_loader_name" <<'PY'
from pathlib import Path
import re
import sys

raw = Path(sys.argv[1]).read_text(encoding="utf-8")
out_path = Path(sys.argv[2])
loader_name = sys.argv[3]
lines = []
replaced = False
for line in raw.splitlines():
    if line.startswith("# LoaderDir ="):
        lines.append("# LoaderDir = @BUNDLE_LOADERS_DIR@")
    elif re.fullmatch(r'"[^"]+' + re.escape(loader_name) + r'"', line):
        lines.append(f'"@BUNDLE_LOADERS_DIR@/{loader_name}"')
        replaced = True
    else:
        lines.append(line)
if not replaced:
    raise RuntimeError(f"Could not find quoted path for {loader_name} in loaders.cache output")
content = "\n".join(lines) + "\n"
if "svg" not in content.lower():
    raise RuntimeError("Generated loaders.cache.in does not advertise SVG support")
out_path.write_text(content, encoding="utf-8")
PY

# Recursively bundle non-system Mach-O dependencies and rewrite install names to @rpath.
python3 - "$contents" "$brew_prefix" "$manifest" <<'PY'
from collections import deque
import os
from pathlib import Path
import shutil
import subprocess
import sys

contents = Path(sys.argv[1]).resolve()
brew_prefix = Path(sys.argv[2]).resolve()
manifest_path = Path(sys.argv[3])
frameworks = contents / "Frameworks"
exe_path = contents / "MacOS" / "Stickies"
loaders = sorted((contents / "Resources" / "lib" / "gdk-pixbuf-2.0" / "loaders").glob("*.so"))


def run_cmd(*args):
    return subprocess.check_output(args, text=True)


def is_system_lib(dep):
    return dep.startswith("/System/") or dep.startswith("/usr/lib/")


def parse_otool_deps(macho_path):
    lines = run_cmd("otool", "-L", str(macho_path)).splitlines()[1:]
    deps = []
    for line in lines:
        stripped = line.strip()
        if not stripped:
            continue
        dep = stripped.split(" (", 1)[0]
        deps.append(dep)
    return deps


def parse_dylib_id(macho_path):
    lines = [l.strip() for l in run_cmd("otool", "-D", str(macho_path)).splitlines()[1:] if l.strip()]
    return lines[0] if lines else None


def parse_rpaths(macho_path):
    rpaths = []
    lines = run_cmd("otool", "-l", str(macho_path)).splitlines()
    for idx, line in enumerate(lines):
        if line.strip() == "cmd LC_RPATH":
            for follow in lines[idx + 1 : idx + 6]:
                s = follow.strip()
                if s.startswith("path "):
                    rpaths.append(s[5:].split(" (offset ", 1)[0])
                    break
    return rpaths


def resolve_dep(dep, current_orig, rpaths, root_exe_dir):
    if dep.startswith("@loader_path/"):
        candidate = current_orig.parent / dep.removeprefix("@loader_path/")
        return candidate if candidate.exists() else None
    if dep.startswith("@executable_path/"):
        candidate = root_exe_dir / dep.removeprefix("@executable_path/")
        return candidate if candidate.exists() else None
    if dep.startswith("@rpath/"):
        tail = dep.removeprefix("@rpath/")
        for rpath in rpaths:
            if rpath.startswith("@loader_path"):
                base = current_orig.parent / rpath.removeprefix("@loader_path").lstrip("/")
            elif rpath.startswith("@executable_path"):
                base = root_exe_dir / rpath.removeprefix("@executable_path").lstrip("/")
            else:
                base = Path(rpath)
            candidate = base / tail
            if candidate.exists():
                return candidate
        fallback = brew_prefix / "lib" / tail
        return fallback if fallback.exists() else None
    if dep.startswith("/"):
        candidate = Path(dep)
        return candidate if candidate.exists() else None
    fallback = brew_prefix / "lib" / dep
    return fallback if fallback.exists() else None


manifest_entries = []
bundled_names = {}
queue = deque()

# Seed executable and pixbuf loaders (we know their original paths from manifest).
orig_manifest = {}
for line in manifest_path.read_text(encoding="utf-8").splitlines():
    if "\t" in line:
        rel, orig = line.split("\t", 1)
        orig_manifest[rel] = Path(orig)

queue.append((exe_path, exe_path, True, False))
for loader in loaders:
    rel = loader.relative_to(contents.parent).as_posix()
    orig_loader = orig_manifest.get(rel, loader)
    queue.append((loader, orig_loader, False, True))

seen_targets = set()
rewrite_plan = []

while queue:
    target, orig_path, is_exe, is_loader = queue.popleft()
    if target in seen_targets:
        continue
    seen_targets.add(target)
    dylib_id = None if is_exe else parse_dylib_id(target)
    rpaths = parse_rpaths(target)
    deps = parse_otool_deps(target)
    changes = []
    for dep in deps:
        if dylib_id and dep == dylib_id:
            continue
        if is_system_lib(dep):
            continue
        resolved = resolve_dep(dep, orig_path, rpaths, exe_path.parent)
        if resolved is None:
            raise RuntimeError(f"Could not resolve dependency {dep} referenced by {target} (orig {orig_path})")
        dep_name = Path(dep).name
        real_resolved = Path(os.path.realpath(resolved))
        dst = frameworks / dep_name
        if dep_name in bundled_names:
            if bundled_names[dep_name] != real_resolved:
                raise RuntimeError(
                    f"Basename collision for {dep_name}: {bundled_names[dep_name]} vs {real_resolved}"
                )
        else:
            bundled_names[dep_name] = real_resolved
            shutil.copy2(real_resolved, dst)
            os.chmod(dst, 0o644)
            manifest_entries.append((f"Contents/Frameworks/{dep_name}", str(real_resolved)))
            queue.append((dst, real_resolved, False, False))
        new_ref = f"@rpath/{dep_name}"
        if dep != new_ref:
            changes.append((dep, new_ref))
    rewrite_plan.append((target, is_exe, is_loader, dylib_id, rpaths, changes))

for target, is_exe, is_loader, dylib_id, old_rpaths, changes in rewrite_plan:
    args = ["install_name_tool"]
    if not is_exe and dylib_id:
        new_id = f"@loader_path/{target.name}" if is_loader else f"@rpath/{target.name}"
        args += ["-id", new_id]
    for old_dep, new_dep in changes:
        args += ["-change", old_dep, new_dep]
    if is_exe:
        desired_rpaths = ["@executable_path/../Frameworks"]
    elif is_loader:
        desired_rpaths = ["@executable_path/../Frameworks", "@loader_path/../../../../Frameworks"]
    else:
        desired_rpaths = ["@loader_path"]
    seen_old = set()
    for rpath in old_rpaths:
        if rpath in seen_old:
            continue
        seen_old.add(rpath)
        if rpath not in desired_rpaths:
            args += ["-delete_rpath", rpath]
    for rpath in desired_rpaths:
        if rpath not in seen_old:
            args += ["-add_rpath", rpath]
    if len(args) > 1:
        args.append(str(target))
        subprocess.check_call(args)

if manifest_entries:
    with manifest_path.open("a", encoding="utf-8") as f:
        for rel, orig in manifest_entries:
            f.write(f"{rel}\t{orig}\n")

# Verify zero external references remain across the entire bundle.
all_binaries = [exe_path] + loaders + sorted(frameworks.glob("*.dylib"))
bad = []
forbidden_fragments = ("/opt/homebrew", "/usr/local", "/Users/")
for binary in all_binaries:
    dylib_id = None if binary == exe_path else parse_dylib_id(binary)
    for dep in parse_otool_deps(binary):
        if is_system_lib(dep):
            continue
        if dep.startswith("@rpath/"):
            target_name = dep.removeprefix("@rpath/")
            if not (frameworks / target_name).is_file():
                bad.append(f"{binary}: missing bundled rpath target {dep}")
        elif any(frag in dep for frag in forbidden_fragments) or dep.startswith("/"):
            bad.append(f"{binary}: forbidden dependency path {dep}")
        elif not (dylib_id and dep == dylib_id):
            bad.append(f"{binary}: unexpected relative dependency {dep}")
    for rpath in parse_rpaths(binary):
        if any(frag in rpath for frag in forbidden_fragments) or rpath.startswith("/"):
            bad.append(f"{binary}: forbidden LC_RPATH {rpath}")

if bad:
    raise RuntimeError("Relocatability check failed:\n" + "\n".join(f"  {item}" for item in bad))
print(f"Bundled and verified {len(bundled_names)} dylibs and {len(loaders)} pixbuf loaders.")
PY

python3 scripts/prepare-macos-notices.py \
    --repo-root "$PWD" \
    --manifest "$manifest" \
    --cargo-target "$CARGO_TARGET" \
    --output-dir "$resources"

# Ensure no dangling symlinks (such as Homebrew relative icon links) remain.
broken_links="$(find "$app" -type l ! -exec test -e {} \; -print)"
if [[ -n "$broken_links" ]]; then
    echo "Broken symlinks found inside bundle:" >&2
    echo "$broken_links" >&2
    exit 1
fi

# Sign inside-out after install_name_tool edits so arm64 never SIGKILLs modified dylibs.
sign_args=()
app_sign_args=()
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
    sign_args=(--force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY")
    app_sign_args=(--force --options runtime --timestamp --entitlements packaging/macos/entitlements.plist --sign "$APPLE_SIGNING_IDENTITY")
else
    sign_args=(--force --sign - --timestamp=none)
    app_sign_args=(--force --sign - --timestamp=none)
fi

shopt -s nullglob
for lib in "$frameworks"/*.dylib "$loaders_dir"/*.so; do
    codesign "${sign_args[@]}" "$lib"
done
shopt -u nullglob
codesign "${app_sign_args[@]}" "$contents/MacOS/Stickies"
codesign "${app_sign_args[@]}" "$app"
codesign --verify --deep --strict --verbose=2 "$app"

zip_path="$out_dir/Stickies-arm64.zip"
ditto -c -k --keepParent "$app" "$zip_path"

# Optional notarization when Developer ID signing and notary credentials are supplied.
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
    if [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
        xcrun notarytool submit "$zip_path" --keychain-profile "$APPLE_NOTARY_PROFILE" --wait
        xcrun stapler staple "$app"
        xcrun stapler validate "$app"
        rm -f "$zip_path"
        ditto -c -k --keepParent "$app" "$zip_path"
    elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_PASSWORD:-}" ]]; then
        xcrun notarytool submit "$zip_path" \
            --apple-id "$APPLE_ID" \
            --team-id "$APPLE_TEAM_ID" \
            --password "$APPLE_APP_PASSWORD" \
            --wait
        xcrun stapler staple "$app"
        xcrun stapler validate "$app"
        rm -f "$zip_path"
        ditto -c -k --keepParent "$app" "$zip_path"
    fi
fi

if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    source_ref="${GITHUB_SHA:-HEAD}"
    git archive --format=zip --output="$out_dir/stickies-macos-source.zip" \
        "$source_ref" Cargo.toml Cargo.lock build.rs LICENSE README.md \
        src assets data migrations packaging/macos packaging/macos.md \
        packaging/README.md scripts/package-macos.sh scripts/prepare-macos-notices.py
fi

(
    cd "$out_dir"
    shasum -a 256 *.zip > SHA256SUMS
    shasum -a 256 -c SHA256SUMS
)
