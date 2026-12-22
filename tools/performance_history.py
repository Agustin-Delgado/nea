"""Writes the section "History by version" of the README from
docs/performance-history.json.

For a new version: add its release (version, date, bytes of the published
nea.exe) and one entry for each day of measures to the JSON file, then run
this script. A measure that was not made has no key: the table leaves its
cell empty. Never fill it with the figure of a different version.

Usage:
  python tools/performance_history.py          write the README
  python tools/performance_history.py --check  exit with 1 if it is out of date
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "docs" / "performance-history.json"
README = ROOT / "README.md"
START = "<!-- history:start (tools/performance_history.py writes this part) -->"
END = "<!-- history:end -->"

MEMORY = [
    ("One blank tab", "blank"),
    ("20 heavy sites, open", "heavy_open"),
    ("20 heavy sites, 5 min idle", "heavy_idle"),
    ("20 light pages, open", "light_open"),
    ("20 light pages, 5 min idle", "light_idle"),
    ("Commit ᵃ", "heavy_commit"),
    ("Taken from the system ᵃ", "heavy_taken"),
]
SPEED = [
    ("Start (ms) ↓", "start"),
    ("CPU at rest (% of one core) ↓", "cpu_rest"),
    ("Speedometer 3.1 ↑", "speedometer"),
    ("JetStream 2.2 ↑", "jetstream"),
    ("MotionMark 1.3.2 ↑", "motionmark"),
]


def row(cells: list[str]) -> str:
    return "| " + " | ".join(cells) + " |"


def measured(entries: list[dict], columns: list[tuple[str, str]], notes: list[str]) -> list[str]:
    """One row for each entry that has a figure in these columns."""
    lines = [
        row(["Version", "Measured on"] + [title for title, _ in columns]),
        "|---|---|" + "---:|" * len(columns),
    ]
    for entry in entries:
        if not any(key in entry for _, key in columns):
            continue
        version = entry["version"]
        if note := entry.get("note"):
            if note not in notes:
                notes.append(note)
            version += f" [{notes.index(note) + 1}]"
        lines.append(row([version, entry["day"]] + [str(entry.get(key, "")) for _, key in columns]))
    return lines


def render(data: dict) -> str:
    entries = data["measurements"]
    notes: list[str] = []
    lines = ["**Memory** (private working set in MB, less is better)", ""]
    lines += measured(entries, MEMORY, notes)
    lines += ["", "**Speed**", ""]
    lines += measured(entries, SPEED, notes)
    lines += ["", "ᵃ 20 heavy sites, 5 min with no input, in MB.", ""]
    lines += [f"{n}. {note}" for n, note in enumerate(notes, 1)]
    lines += ["", "<details>", "<summary><b>Installed size of each release</b></summary>", ""]
    lines += [row(["Version", "Date", "`nea.exe` (MB)", "Change (KB)"]), "|---|---|---:|---:|"]
    before = None
    for release in data["releases"]:
        size = release["exe_bytes"]
        change = f"{(size - before) / 1024:+.0f}" if size and before else ""
        shown = f"{size / 1048576:.2f}" if size else "not published"
        lines.append(row([release["version"], release["date"], shown, change]))
        before = size or before
    lines += ["", "</details>"]
    return "\n".join(lines)


def main() -> int:
    text = README.read_text(encoding="utf-8")
    head, rest = text.split(START)
    _, tail = rest.split(END)
    new = f"{head}{START}\n\n{render(json.loads(DATA.read_text(encoding='utf-8')))}\n\n{END}{tail}"
    if "--check" in sys.argv:
        return int(new != text)
    README.write_text(new, encoding="utf-8", newline="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
