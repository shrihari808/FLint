#!/usr/bin/env python3
"""Text rules for the FLint repository, run by CI (`python3 scripts/check_text.py`).

1. No em dash (U+2014) in any tracked text file. Project rule: use plain punctuation.
2. No non-ASCII character inside a string literal in plugin/Source. juce::String's
   `const char*` constructor reads bytes as ASCII, so a raw UTF-8 literal shows up as mojibake
   such as "â€¢" (beta.1 bug #3). Use plain ASCII, or the glyphs in flint::text
   (FLintLookAndFeel.h), which are built with juce::CharPointer_UTF8 and \\x escapes.

Exits 1 and lists every offending line when a rule is broken.
"""
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
EM_DASH = chr(0x2014)  # written as a code point so this file passes its own check
BINARY_SUFFIXES = {".png", ".jpg", ".jpeg", ".gif", ".ico", ".icns", ".flp", ".wav", ".flac", ".zip"}
# A C/C++ string literal; escapes are skipped so \" does not end it.
STRING_LITERAL = re.compile(r'"(?:[^"\\\n]|\\.)*"')


def tracked_files():
    out = subprocess.run(
        ["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True
    ).stdout
    return [ROOT / p for p in out.decode("utf-8").split("\0") if p]


def read_text(path):
    if path.suffix.lower() in BINARY_SUFFIXES:
        return None
    try:
        return path.read_text(encoding="utf-8")
    except (UnicodeDecodeError, OSError):
        return None


def strip_line_comment(line):
    """Drop a trailing // comment that is not inside a string literal."""
    in_string = False
    i = 0
    while i < len(line):
        c = line[i]
        if in_string:
            if c == "\\":
                i += 2
                continue
            if c == '"':
                in_string = False
        elif c == '"':
            in_string = True
        elif line.startswith("//", i):
            return line[:i]
        i += 1
    return line


def main():
    problems = []

    for path in tracked_files():
        text = read_text(path)
        if text is None:
            continue
        rel = path.relative_to(ROOT).as_posix()
        for n, line in enumerate(text.splitlines(), 1):
            if EM_DASH in line:
                problems.append(f"{rel}:{n}: em dash (use plain punctuation)")

        if rel.startswith("plugin/Source/") and path.suffix in {".cpp", ".h"}:
            in_block_comment = False
            for n, line in enumerate(text.splitlines(), 1):
                code = line
                if in_block_comment:
                    end = code.find("*/")
                    if end < 0:
                        continue
                    code = code[end + 2 :]
                    in_block_comment = False
                code = strip_line_comment(code)
                start = code.find("/*")
                if start >= 0 and "*/" not in code[start:]:
                    in_block_comment = True
                    code = code[:start]
                for literal in STRING_LITERAL.findall(code):
                    if any(ord(ch) > 127 for ch in literal):
                        problems.append(
                            f"{rel}:{n}: non-ASCII string literal {literal} "
                            "(use ASCII or flint::text)"
                        )

    if problems:
        print("Text rules broken:")
        for p in problems:
            print("  " + p)
        sys.exit(1)
    print("Text rules OK")


if __name__ == "__main__":
    main()
