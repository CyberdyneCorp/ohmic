#!/usr/bin/env python3
"""Write docs/ngspice-examples.md: every example netlist of ngspice, whether it runs, and why its results differ.

    python3 tools/ngspice_examples.py run ngspice-47 --ngspice ngspice --results results.json
    python3 tools/ngspice_examples.py write --results results.json

`run` takes long. It runs each netlist as it is in both programs, as `tools/survey_ngspice.py` does, and compares the
results as `tools/compare_decks.py` does. `write` adds the causes from `tools/ngspice_examples.toml`, which people have found,
and counts. A netlist that differs, or that could not be compared, without a cause there is an error.

The netlists come from others; both tools tell how they are kept from starting programs.
"""

import argparse
import collections
import fnmatch
import json
import os
import re
import shutil
import sys
import tempfile
import tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import compare_decks
import survey_ngspice

TOOLS = Path(__file__).resolve().parent
PAGE = TOOLS.parent / "docs" / "ngspice-examples.md"
# Netlists that write the tables which others read. They run first, in both programs.
FIRST = "table-generator-*"
OUTCOMES = {"runs": "yes", "fails": "no", "stopped": "too slow"}
# What a cause can say, and how the page counts it.
VERDICTS = {
    "agree": "The results agree within 1 %",
    "agree by hand": "The results agree, compared in another way than by this tool",
    "ngspice": "They differ, and those of ngspice are wrong or less exact",
    "both": "They differ, and both are right: random numbers, oscillators, more than one solution",
    "ohmic": "They differ, and those of Ohmic are wrong or less exact",
    "ohmic lacks": "Ohmic does not have something, or finds no solution, and says so",
    "ngspice lacks": "ngspice gives no results: a missing file or model, another program, or a time limit",
    "nothing": "Neither has something to simulate: parts of netlists, and tests of messages",
    "open": "The cause is not known",
}


def examine(deck, options, home):
    """Everything the programs do with one netlist."""
    path, has_script = deck
    part = Path(*path.relative_to(options.top).parts[:2])
    with tempfile.TemporaryDirectory(dir=home) as folder:
        # Netlists of one folder write files that others read at the same time.
        own = argparse.Namespace(**vars(options) | {"top": Path(folder)})
        shutil.copytree(options.top / part, own.top / part, symlinks=True)
        found = survey_ngspice.survey((own.top / path.relative_to(options.top), has_script), own, home)
    compared = argparse.Namespace(**vars(options) | {"top": options.top / part, "seconds": options.compare_seconds})
    compared.pspice = names(options.notes["pspice"], found["file"])
    lines, is_good = compare_decks.compare(path, compared, home)
    found["agrees"] = is_good
    found["details"] = [line.replace(f"{options.top}/", "").strip() for line in lines]
    print(found["details"][0], flush=True)
    return found


def names(patterns, file):
    return any(fnmatch.fnmatchcase(file, pattern) for pattern in patterns)


def run(options):
    options.notes = tomllib.loads(options.notes.read_text())
    options.ohmic, options.ngspice = (str(Path(program).resolve()) for program in (options.ohmic, options.ngspice))
    with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as home:
        options.top = Path(folder).resolve()
        for part in ("examples", "tests"):
            shutil.copytree(options.distribution / part, options.top / part)
        for path in sorted(options.top.rglob(FIRST)):
            survey_ngspice.survey((path, True), options, home)
        decks = [deck for deck in survey_ngspice.find_decks(options.top) if options.only in str(deck[0])]
        with ThreadPoolExecutor(options.jobs) as pool:
            results = list(pool.map(lambda deck: examine(deck, options, home), decks))
    options.results.write_text(json.dumps(results, indent=1))


def cause_of(result, notes):
    """The verdict on a netlist and the cause in words. The last cause that names the file counts."""
    named = [cause for cause in notes["cause"] if names(cause["files"], result["file"])]
    if named and (named[-1].get("always") or not result["agrees"]):
        return named[-1]["verdict"], named[-1]["text"]
    if result["agrees"]:
        return "agree", ""
    if result["ohmic"] == "fails" and result["ngspice"] == "runs":
        return "ohmic lacks", short(result["error"])
    for reason in notes["reason"]:
        if result["ngspice"] != "runs" and re.search(reason["ngspice"], result["ngspice_error"] or result["ngspice"]):
            # What Ohmic says matters only where ngspice would have something to compare with.
            own = f"; Ohmic: {short(result['error'])}" if result["ohmic"] == "fails" and reason["verdict"] != "nothing" else ""
            return reason["verdict"], reason["text"] + own
    return "open", "; ".join(result["details"][:2])


def short(text):
    text = re.sub(r"^E\d+ |^\[E\d+\] ", "", text)
    return text if len(text) <= 160 else text[:160].rsplit(" ", 1)[0] + " ..."


def cell(text):
    """Text of others, so that Markdown takes nothing in it for a sign of its own."""
    return text.replace("\\", "\\\\").replace("|", "\\|")


def table(rows):
    return ["| " + " | ".join(row) + " |" for row in rows]


def page(results, notes):
    """The text of the page, and the netlists without a cause."""
    judged = [(result, *cause_of(result, notes)) for result in results]
    count = collections.Counter(verdict for _, verdict, _ in judged)
    runs = collections.Counter((result["ohmic"] == "runs", result["ngspice"] == "runs") for result in results)
    stopped = collections.Counter(program for result in results for program in ("ohmic", "ngspice") if result[program] == "stopped")
    lines = [
        "# The example netlists of ngspice",
        "",
        "<!-- Written by tools/ngspice_examples.py; the causes are in tools/ngspice_examples.toml. -->",
        "",
        f"All {len(results)} files in the examples and tests of ngspice 47 that end in `.cir`, `.sp`, `.net` or `.spice` or hold a script, also those",
        "that are only parts of a netlist. \"Runs\" means that the program ends without an error message. Results agree when every signal that both",
        "programs give differs by at most 1 % of its range, with edges at most 0.2 % of the simulated time apart, and both go on to the same time.",
        "The first columns are for the netlist as it is. " + ", ".join(f"`{name}`" for name in notes["pspice"]),
        "are compared in the PSpice dialect of both programs, for which they are written.",
        "What differs in general is in the [differences from ngspice](guide/differences-from-ngspice.md).",
        "",
        "`just ngspice-examples run ngspice-47 --ngspice ngspice --results results.json` runs and compares them, and",
        "`just ngspice-examples write --results results.json` writes this page. Numbers near the time limits change with the load of the machine.",
        "",
        "## Counts",
        "",
        *table([["Runs in", "Netlists"], ["---", "---"], ["both", str(runs[True, True])], ["Ohmic only", str(runs[True, False])], ["ngspice only", str(runs[False, True])], ["neither", str(runs[False, False])]]),
        "",
        f"Of those that do not run, {stopped['ohmic']} reach the time limit in Ohmic and {stopped['ngspice']} in ngspice.",
        "",
        *table([["Results", "Meaning", "Netlists"], ["---", "---", "---"], *([name, VERDICTS[name], str(count[name])] for name in VERDICTS)]),
        "",
        "Each of these files counts, also where one netlist exists in several copies.",
        "",
        "## Faults of Ohmic that this comparison has found",
        "",
        "All of these are repaired, and the tables below show the results after that.",
        "",
        *table([["Netlists", "Fault"], ["---", "---"], *([", ".join(f"`{name}`" for name in fault["files"]), fault["text"]] for fault in notes["repaired"])]),
    ]
    folders = collections.defaultdict(list)
    for result, verdict, text in judged:
        folder, _, name = result["file"].rpartition("/")
        folders["/".join(folder.split("/")[:2])].append([f"`{result['file'].split('/', 2)[-1]}`" if folder.count("/") else f"`{name}`", OUTCOMES[result["ohmic"]], OUTCOMES[result["ngspice"]], verdict, cell(text)])
    for folder, rows in sorted(folders.items()):
        lines += ["", f"## {folder}", "", *table([["Netlist", "Ohmic", "ngspice", "Results", "Cause"], ["---"] * 5, *rows])]
    return "\n".join(lines) + "\n", [(result["file"], text) for result, verdict, text in judged if verdict == "open"]


def write(options):
    notes = tomllib.loads(options.notes.read_text())
    causes = notes["cause"] + notes["repaired"]
    if wrong := {cause["verdict"] for cause in notes["cause"] + notes["reason"]} - set(VERDICTS):
        sys.exit(f"unknown verdicts: {', '.join(wrong)}")
    results = json.loads(options.results.read_text())
    names = [result["file"] for result in results]
    for pattern in (pattern for cause in causes for pattern in cause["files"]):
        if not fnmatch.filter(names, pattern):
            print(f"no netlist is named {pattern}", file=sys.stderr)
    text, unknown = page(results, notes)
    options.page.write_text(text)
    for name, details in unknown:
        print(f"without a cause: {name}: {details}")
    return 1 if unknown else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    runs = commands.add_parser("run", help="run and compare the netlists")
    runs.add_argument("distribution", type=Path, help="unpacked source archive of ngspice")
    runs.add_argument("--ohmic", default="target/release/ohmic")
    runs.add_argument("--ngspice", default=os.environ.get("NGSPICE") or shutil.which("ngspice"))
    runs.add_argument("--only", default="", help="a text that the names of the netlists must have")
    runs.add_argument("--jobs", type=int, default=4)
    runs.add_argument("--seconds", type=float, default=60, help="time limit of Ohmic for one netlist as it is")
    runs.add_argument("--ngspice-seconds", type=float, default=60, help="the same for ngspice")
    runs.add_argument("--compare-seconds", type=float, default=300, help="time limit of each program for the comparison")
    runs.add_argument("--limit", type=float, default=0.01, help="largest error, as a share of the range")
    runs.add_argument("--shift", type=float, default=0.002, help="largest shift of an edge, as a share of the time")
    runs.add_argument("--tolerances", default="")
    runs.add_argument("--keep", type=Path)
    writes = commands.add_parser("write", help="write the page")
    writes.add_argument("--page", type=Path, default=PAGE)
    for one in (runs, writes):
        one.add_argument("--notes", type=Path, default=TOOLS / "ngspice_examples.toml", help="the causes, and which netlists are for PSpice")
        one.add_argument("--results", type=Path, required=True, help="JSON file between the two commands")
    options = parser.parse_args()
    if options.command == "run" and not options.ngspice:
        parser.error("ngspice was not found; name it with --ngspice")
    return run(options) if options.command == "run" else write(options)


if __name__ == "__main__":
    sys.exit(main())
