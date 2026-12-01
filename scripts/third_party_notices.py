#!/usr/bin/env python3
"""Write THIRD_PARTY_NOTICES.txt for a FLint release.

Lists every third-party Rust crate in the daemon (name, version, licence expression) followed
by the licence / notice files each crate ships, then JUCE's and the VST3 SDK's licences when a
JUCE folder is given. Permissive licences (MIT, BSD, Apache-2.0, ...) require these notices to
travel with the binaries.

    python scripts/third_party_notices.py --daemon daemon --out THIRD_PARTY_NOTICES.txt \
        [--juce-dir build/_deps/juce-src]
"""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright)([-._].*)?$", re.IGNORECASE)


def crate_license_files(manifest_path: str):
    crate_dir = Path(manifest_path).parent
    files = []
    for f in sorted(crate_dir.iterdir()):
        if f.is_file() and LICENSE_FILE.match(f.name):
            files.append(f)
    return files


def read_text(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace").strip()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--daemon", default="daemon", help="Cargo workspace folder")
    ap.add_argument("--out", default="THIRD_PARTY_NOTICES.txt")
    ap.add_argument("--juce-dir", default=None, help="JUCE source folder (adds JUCE + VST3 SDK licences)")
    args = ap.parse_args()

    meta = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked"],
            cwd=args.daemon,
        )
    )
    workspace = set(meta["workspace_members"])
    crates = sorted(
        (p for p in meta["packages"] if p["id"] not in workspace),
        key=lambda p: (p["name"].lower(), p["version"]),
    )

    out = []
    out.append("FLint third-party notices")
    out.append("=" * 25)
    out.append("")
    out.append("FLint (plugin: AGPL-3.0-or-later, daemon: MIT; see LICENSE.md) includes the")
    out.append("following third-party software. Each is used under the licence shown.")
    out.append("")

    missing = []
    out.append(f"Rust crates in flint-daemon ({len(crates)})")
    out.append("-" * 40)
    for p in crates:
        out.append(f"{p['name']} {p['version']}  —  {p.get('license') or p.get('license_file') or 'see below'}")
    out.append("")

    # Each distinct licence / notice text once, followed by the crates that ship it.
    texts = {}  # normalized text -> (text, [crate labels])
    for p in crates:
        label = f"{p['name']} {p['version']}"
        files = crate_license_files(p["manifest_path"])
        if not files:
            missing.append(p["name"])
        for f in files:
            text = read_text(f)
            key = " ".join(text.split())
            texts.setdefault(key, (text, []))[1].append(label)

    out.append("Licence and notice texts")
    out.append("-" * 40)
    out.append("")
    for text, users in sorted(texts.values(), key=lambda tu: tu[1][0].lower()):
        out.append("=" * 78)
        out.append("Used by: " + ", ".join(users))
        out.append("=" * 78)
        out.append(text)
        out.append("")
    if missing:
        out.append("=" * 78)
        out.append("Crates that publish no licence file (their licence expression above applies,")
        out.append("with the standard text of that licence): " + ", ".join(missing))
        out.append("")

    if args.juce_dir:
        juce = Path(args.juce_dir)
        extras = [("JUCE", juce / "LICENSE.md")]
        vst3 = sorted(juce.glob("modules/juce_audio_processors*/format_types/VST3_SDK/LICENSE*"))
        extras += [("Steinberg VST3 SDK (bundled with JUCE)", f) for f in vst3]
        for title, f in extras:
            out.append("=" * 78)
            out.append(title)
            out.append("=" * 78)
            out.append(read_text(f) if f.is_file() else f"(licence file not found at {f})")
            out.append("")

    Path(args.out).write_text("\n".join(out) + "\n", encoding="utf-8")
    print(f"wrote {args.out}: {len(crates)} crates, {len(missing)} without a licence file"
          + (f" ({', '.join(missing[:12])}{'...' if len(missing) > 12 else ''})" if missing else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
