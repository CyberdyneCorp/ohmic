#!/usr/bin/env python3
"""Check what Ohmic has of the manual of ngspice, and write docs/ngspice-manual.md.

    python3 tools/ngspice_manual.py check --ngspice ngspice [--only word]
    python3 tools/ngspice_manual.py write

The list is in `tools/ngspice_manual/*.toml`. Each entry is one element, statement, option, command or function with a small
netlist, which `check` runs in both programs. The verdict of the entry has to fit what they do:

    same       Both give the same results.
    better     The results differ, or only Ohmic gives some, and `why` says what is wrong in ngspice.
    different  The same, where neither is wrong, or where Ohmic asks for another way to write it.
    missing    Ohmic does not have it, and says so with an error or a warning.
    left out   The same, on purpose; `why` gives the reason.

So a feature that Ohmic ignores without a word is always an error here. A group has a `deck` with ITEM in it, or each entry has
its own `deck`. A netlist with a script is compared by what the script prints, any other by all results of its analyses. Keys:

    run       "plain" runs a netlist without a script as it is, and compares the lines `name = value` that it prints
    ohmic     A pattern that the output of Ohmic must have
    ngspice   The same for ngspice. With these two alone nothing else is compared.
    files     Files to write beside the netlist, by name
    written   A file that the netlist writes, whose text is compared, too
    init      Lines for the `.spiceinit` of ngspice, such as a compatibility mode, and `dialect` the same for Ohmic
    unchecked Why no netlist can show it, for things of a terminal or a window
"""

import argparse
import collections
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import compare_decks
from compare_ngspice import read_plots

TOOLS = Path(__file__).resolve().parent
LIST = TOOLS / "ngspice_manual"
PAGE = TOOLS.parent / "docs" / "ngspice-manual.md"
VERDICTS = {
    "same": "Both programs give the same results",
    "better": "The results differ, or only Ohmic has some, for a reason that speaks for Ohmic",
    "different": "They differ for another reason, or Ohmic wants it written in another way",
    "missing": "Ohmic does not have it, and says so with an error or a warning",
    "left out": "The same, on purpose",
}
KEYS = {"name", "item", "deck", "what", "verdict", "why", "run", "ohmic", "ngspice", "files", "written", "init", "dialect", "unchecked", "tolerance", "floor"}
# What ngspice prints about its work.
NOISE = re.compile(
    r"^(Note|Warning|Circuit|Doing analysis|Using |No\. of Data Rows|Reset re-loads|Initial Transient|Node +Voltage|-+$|-+ +-+|Date:|Reducing|"
    r"Trying|Supplies|Transient op|Original line|Simulation interrupted|binary raw file|ASCII raw file|Total |Index  |\*+$|"
    r"Reading|Loading|done\.|ngspice-\d+ done|Current directory|I?FFT:|\s*$)|scale vector|^ .* v ?s? .*$",
    re.IGNORECASE,
)
# The operating point before a transient analysis, which ngspice prints without being asked.
START = re.compile(r"Initial Transient Solution\n-+\n\nNode +Voltage\n-+ +-+\n(?:.+\n)*")
FAILURE = re.compile(r"\b(error|fatal|unknown|unrecogni[sz]ed|no such|not found|not available|can't|cannot|undefined|aborted|syntax)\b", re.IGNORECASE)
NUMBER = re.compile(r"[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?")
# A measurement as `ohmic run` shows it, such as `  delay  520.604n`.
MEASURED = re.compile(r"^  ([\w.]+) +([-+]?\d[\d.]*)(T|G|Meg|k|m|u|n|p|f|a)?(?: \S+)?$")
SCALES = {None: 1, "T": 1e12, "G": 1e9, "Meg": 1e6, "k": 1e3, "m": 1e-3, "u": 1e-6, "n": 1e-9, "p": 1e-12, "f": 1e-15, "a": 1e-18}
VALUE = re.compile(r"^\s*([\w.#@()\[\]]+)\s*=\s*([-+]?\d[\d.]*(?:[eE][-+]?\d+)?)")


def entries():
    """All entries in the order of the manual, with the keys of their groups."""
    found = []
    for path in sorted(LIST.glob("*.toml")):
        for group in tomllib.loads(path.read_text())["group"]:
            common = {key: value for key, value in group.items() if key not in ("chapter", "title", "entries")}
            for entry in group["entries"]:
                entry = {"verdict": "same", "chapter": group["chapter"], "title": group["title"]} | common | entry
                if "deck" in entry:
                    entry["deck"] = entry["deck"].replace("ITEM", entry.get("item", ""))
                unknown = set(entry) - KEYS - {"chapter", "title"}
                if unknown or entry["verdict"] not in VERDICTS or not entry.get("what"):
                    raise SystemExit(f"{path.name}: {entry.get('name')}: {unknown or 'the verdict or `what` is not right'}")
                found.append(entry)
    return found


class Ran:
    """What a program did with a netlist."""

    def __init__(self, code, out, err, plots, written):
        self.code, self.out, self.err, self.plots, self.written = code, out, err, plots, written

    @property
    def failed(self):
        """Whether something went wrong, apart from a script that simulates nothing."""
        errors = [line for line in self.err.splitlines() if line.startswith("error")]
        return self.code != 0 and not (errors and all("the script ran no simulation" in line for line in errors))

    @property
    def text(self):
        return self.out + self.err

    def problems(self):
        """Lines of messages that tell of a problem."""
        return [line.strip() for line in self.text.splitlines() if re.match(r"\s*(error|warning)|.*\bW\d{4}\b", line, re.IGNORECASE) or FAILURE.search(line)]


def has_script(entry):
    return ".control" in entry["deck"]


def text_of(entry, folder):
    """The netlist to run. One without a script gets one that writes all results."""
    lines = ["manual", entry["deck"].strip("\n")]
    if not has_script(entry) and entry.get("run") != "plain":
        lines += [".control", "run", *(line.replace("TOP", str(folder)) for line in compare_decks.WRITE), ".endc"]
    return "\n".join([*lines, ".end"]) + "\n"


def execute(entry, command, is_ohmic, home):
    with tempfile.TemporaryDirectory(dir=home) as top:
        folder, out = Path(top) / "deck", Path(top) / "plots"
        folder.mkdir()
        out.mkdir()
        for name, text in entry.get("files", {}).items():
            (folder / name).write_text(text)
        text = text_of(entry, out)
        if is_ohmic and "dialect" in entry:
            text = text.replace("\n.end\n", f"\n.options dialect={entry['dialect']}\n.end\n")
        if not is_ohmic and "init" in entry:
            (folder / ".spiceinit").write_text(entry["init"] + "\n")
        (folder / "deck.cir").write_text(text)
        environment = {"HOME": str(folder), "PATH": home}
        try:
            ran = subprocess.run([*command, "deck.cir"], cwd=folder, env=environment, timeout=60, stdin=subprocess.DEVNULL, capture_output=True, check=False)
        except subprocess.TimeoutExpired:
            return Ran(-1, "", "error: it took more than a minute", {}, "")
        plots = {path.stem: list(read_plots(path)) for path in out.glob("*.raw") if path.stem != "const"}
        written = folder / entry.get("written", "-")
        content = written.read_bytes().decode("latin-1") if written.is_file() else ""
        return Ran(ran.returncode, ran.stdout.decode("latin-1"), ran.stderr.decode("latin-1"), plots, content)


def words(text):
    """The words and numbers of what a script printed, without what the programs say about their work."""
    lines = [line for line in START.sub("", text).splitlines() if not NOISE.search(line)]
    return [word for line in lines for word in line.replace(",", " ").split()]


def values(text):
    found = {name.lower(): float(value) for name, value in (line.groups() for line in map(VALUE.match, text.splitlines()) if line)}
    measured = text.partition("\nMeasurements\n")[2].splitlines()
    for name, value, scale in (line.groups() for line in map(MEASURED.match, measured) if line):
        found[name.lower()] = float(value) * SCALES[scale]
    return {name: value for name, value in found.items() if name != "stack"}


def same_word(ours, theirs, entry):
    if ours.lower() == theirs.lower():
        return True
    try:
        a, b = float(ours), float(theirs)
    except ValueError:
        return False
    return math.isclose(a, b, rel_tol=entry.get("tolerance", 1e-3), abs_tol=entry.get("floor", 1e-12))


def compare_text(ours, theirs, entry):
    """The first difference between two texts, or nothing."""
    ours, theirs = words(ours), words(theirs)
    for a, b in zip(ours, theirs):
        if not same_word(a, b, entry):
            return f"`{a}` instead of `{b}`"
    if len(ours) != len(theirs):
        rest = " ".join((ours[len(theirs) :] or theirs[len(ours) :])[:6])
        return f"{len(ours)} words instead of {len(theirs)}: {rest}"
    return "" if ours else "nothing to compare"


def compare_values(ours, theirs, entry):
    ours, theirs = values(ours), values(theirs)
    if not theirs or not ours:
        return "nothing to compare"
    for name, value in theirs.items():
        if name in ours and not same_word(str(ours[name]), str(value), entry):
            return f"{name}: {ours[name]:g} instead of {value:g}"
    return "" if set(theirs) <= set(ours) else f"without {', '.join(sorted(set(theirs) - set(ours)))}"


def compare_plots(ours, theirs, entry):
    ours, theirs = compare_decks.by_names(ours, theirs)
    if not theirs:
        return "nothing to compare"
    limit, count = entry.get("tolerance", 1e-2), 0
    for name in theirs:
        if name not in ours:
            return f"without the plot {name}"
        for one, other in zip(ours[name], theirs[name]):
            found = list(compare_decks.compare_plot(one, other, 0.002, limit))
            count += len(found)
            for signal, error, _ in found:
                if not error <= limit:
                    return f"{signal} of {name} is {error:.1e} off"
    return "" if count else "nothing to compare"


def judge(entry, ours, theirs):
    """The difference between the results, or nothing."""
    if has_script(entry):
        found = compare_text(ours.out, theirs.out, entry)
    elif entry.get("run") == "plain":
        found = compare_values(ours.text, theirs.text, entry)
    else:
        found = compare_plots(ours.plots, theirs.plots, entry)
    if "written" in entry and found in ("", "nothing to compare"):
        found = compare_text(ours.written, theirs.written, entry)
    return found


def check(entry, options, home):
    """Return a mistake in the verdict of an entry, or nothing, and what the programs did."""
    if "unchecked" in entry:
        return "", ""
    if "deck" not in entry:
        return "it has no netlist", ""
    ours = execute(entry, [options.ohmic, "run", "--allow-write"], True, home)
    theirs = execute(entry, [options.ngspice, "-b"], False, home)
    patterns = [(name, entry[name], ran) for name, ran in (("ohmic", ours), ("ngspice", theirs)) if name in entry]
    for name, pattern, ran in patterns:
        if not re.search(pattern, ran.text + ran.written, re.MULTILINE):
            return f"the output of {name} does not have `{pattern}`", details(ours, theirs, options)
    verdict = entry["verdict"]
    found = judge(entry, ours, theirs) if verdict != "same" or not patterns else ""
    said = ours.problems() if ours.failed or verdict in ("missing", "left out") else []
    seen = "; ".join(part for part in (found, *said[:2]) if part) or "the results agree"
    if verdict == "same":
        mistake = seen if found or ours.failed and "ohmic" not in entry else ""
    elif verdict in ("missing", "left out"):
        mistake = "" if ours.failed or said else f"Ohmic says nothing: {seen}"
    else:
        mistake = "" if found or ours.failed or patterns else "the results agree"
    if not mistake and verdict != "same" and not entry.get("why"):
        mistake = "it needs a reason in `why`"
    return mistake, details(ours, theirs, options) if mistake else seen


def details(ours, theirs, options):
    if not options.verbose:
        return ""
    if ours.plots or theirs.plots:
        # The operating point that both print says nothing new.
        return "\n".join(f"  {name}: {line}" for name, ran in (("Ohmic", ours), ("ngspice", theirs)) for line in ran.problems()[:6])
    parts = [("Ohmic", ours.out + ours.err + ours.written), ("ngspice", theirs.out + theirs.err + theirs.written)]
    shown = {name: [line for line in text.splitlines() if not NOISE.search(line)][: options.lines] for name, text in parts}
    return "\n".join(f"  --- {name}\n" + "\n".join(f"  {line}" for line in lines) for name, lines in shown.items())


def run(options):
    wanted = [entry for entry in entries() if options.only.lower() in f"{entry['chapter']} {entry['title']} {entry['name']}".lower()]
    options.ohmic, options.ngspice = (str(Path(program).resolve()) for program in (options.ohmic, options.ngspice))
    bad = 0
    with tempfile.TemporaryDirectory() as home, ThreadPoolExecutor(options.jobs) as pool:
        for entry, (mistake, seen) in zip(wanted, pool.map(lambda entry: check(entry, options, home), wanted)):
            if mistake or options.verbose:
                bad += bool(mistake)
                print(f"{'FAIL' if mistake else 'ok  '} {entry['chapter']} {entry['name']} ({entry['verdict']}): {mistake}")
                if seen:
                    print(seen, flush=True)
    print(f"\n{len(wanted)} entries, {bad} whose verdict is not right")
    return 1 if bad else 0


def cell(text):
    return " ".join(text.split()).replace("|", "\\|")


def page(found):
    """The text of the page."""
    total = collections.Counter(entry["verdict"] for entry in found)
    lines = [
        "# The manual of ngspice, item by item",
        "",
        "<!-- Written by tools/ngspice_manual.py; the entries are in tools/ngspice_manual/. -->",
        "",
        "Every element, statement, analysis, option, function, variable, command, measurement and code model in the manual of ngspice 47",
        "(version 47+ of 15 November 2026), and what Ohmic does with it. The first column is the chapter of the manual, whose text is on the",
        "[pages of ngspice](https://ngspice.sourceforge.io/docs.html). Small netlists that run in both programs decide on each line, apart from",
        "what only a terminal or a window can show. What differs in general is in the [differences from ngspice](guide/differences-from-ngspice.md),",
        "and what becomes of its example netlists in [another list](ngspice-examples.md).",
        "",
        "`just ngspice-manual check --ngspice ngspice` runs the netlists again, and `just ngspice-manual write` writes this page.",
        "",
        "| Verdict | Meaning | Items |",
        "| --- | --- | --- |",
        *(f"| {verdict} | {meaning} | {total[verdict]} |" for verdict, meaning in VERDICTS.items()),
        f"| all | | {len(found)} |",
        "",
    ]
    by_title = {}
    for entry in found:
        by_title.setdefault(entry["title"], []).append(entry)
    for title, group in by_title.items():
        lines += [f"## {title}", "", "| Chapter | Item | What it does | Ohmic | Remark |", "| --- | --- | --- | --- | --- |"]
        lines += [f"| {entry['chapter']} | {cell(entry['name'])} | {cell(entry['what'])} | {entry['verdict']} | {cell(entry.get('why', ''))} |" for entry in group]
        lines.append("")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("action", choices=["check", "write"])
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--ngspice", default=os.environ.get("NGSPICE") or shutil.which("ngspice"))
    parser.add_argument("--only", default="", help="check only entries with this text in the chapter, title or name")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--verbose", "-v", action="store_true", help="show what both programs printed")
    parser.add_argument("--lines", type=int, default=40)
    options = parser.parse_args()
    if options.action == "write":
        PAGE.write_text(page(entries()))
        return 0
    if not options.ngspice:
        parser.error("ngspice was not found; name it with --ngspice")
    return run(options)


if __name__ == "__main__":
    sys.exit(main())
