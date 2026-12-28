#!/usr/bin/env python3
"""Count how many example netlists of the ngspice distribution run, and why the others do not.

    python3 tools/survey_ngspice.py --ohmic target/release/ohmic ngspice-47 --output survey.json

The folders `examples` and `tests` of the distribution are copied to a temporary folder first, as netlists
write files. A netlist is a file ending in `.cir`, `.sp`, `.net` or `.spice`, or one with a `.control` script,
so parts of netlists count too. It "runs" when the program ends with the code 0 and without an error message.

The netlists come from others. Ohmic never starts programs for them. ngspice does, so it gets an empty
search path, a home folder of its own and no display.
"""

import argparse
import collections
import json
import os
import re
import resource
import shutil
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ENDINGS = {".cir", ".sp", ".net", ".spice"}
SCRIPT = re.compile(r"^\s*\.control\b", re.IGNORECASE | re.MULTILINE)
# How ngspice words what it does not stop for: it ends with the code 0 all the same.
NGSPICE_ERROR = re.compile(r"^\s*(fatal )?error\b|simulation\(s\) aborted|no simulations run", re.IGNORECASE | re.MULTILINE)
LARGEST_FILE = 2**30


def find_decks(top):
    """Yield (path, whether it has a script) for every netlist below `top`."""
    for path in sorted(path for path in top.rglob("*") if path.is_file()):
        has_script = bool(SCRIPT.search(path.read_text(encoding="latin-1")))
        if has_script or path.suffix.lower() in ENDINGS:
            yield path, has_script


def limit_files():
    resource.setrlimit(resource.RLIMIT_FSIZE, (LARGEST_FILE, LARGEST_FILE))


def run(command, folder, seconds, environment):
    """Return the exit code, or None after the time limit, and everything printed."""
    try:
        ran = subprocess.run(
            command, cwd=folder, env=environment, timeout=seconds, preexec_fn=limit_files,
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False,
        )
    except subprocess.TimeoutExpired:
        return None, ""
    return ran.returncode, ran.stdout.decode("latin-1")


def first_error(text):
    """The first error of Ohmic without its place, or an empty text."""
    for line in text.splitlines():
        if found := re.search(r"\berror(\[\w+\])?: (.*)", line):
            return f"{found[1] or ''} {found[2]}".strip()
    return ""


def first_ngspice_error(text):
    """The first message of ngspice that tells of an error, or an empty text."""
    return next((line.strip() for line in text.splitlines() if NGSPICE_ERROR.search(line)), "")


def survey(deck, options, home):
    path, has_script = deck
    ours, printed = run([options.ohmic, "run", path.name], path.parent, options.seconds, {"HOME": home})
    result = {"file": str(path.relative_to(options.top)), "script": has_script, "error": first_error(printed)}
    result["ohmic"] = "stopped" if ours is None else "runs" if ours == 0 and not result["error"] else "fails"
    if options.ngspice:
        environment = {"HOME": home, "PATH": home, "SPICE_ASCIIRAWFILE": "0"}
        theirs, said = run([options.ngspice, "-b", path.name], path.parent, options.ngspice_seconds, environment)
        is_good = theirs == 0 and not NGSPICE_ERROR.search(said)
        result["ngspice_error"] = first_ngspice_error(said)
        result["ngspice"] = "stopped" if theirs is None else "runs" if is_good else "fails"
    return result


def reason(error):
    """An error with its names left out, so that equal reasons count together."""
    return re.sub(r"`[^`]*`", "`..`", re.sub(r"\b\d[\w.+-]*", "N", error))


def report(results):
    for has_script in (True, False):
        chosen = [one for one in results if one["script"] == has_script]
        print(f"\n{len(chosen)} netlists {'with' if has_script else 'without'} a script")
        for program in ("ohmic", "ngspice"):
            print(f"  {program}:", dict(collections.Counter(one[program] for one in chosen if program in one)))
    print("\nFirst errors of Ohmic; in brackets how many of these ngspice runs")
    failed = [one for one in results if one["ohmic"] == "fails"]
    groups = collections.defaultdict(list)
    for one in failed:
        groups[reason(one["error"])].append(one)
    for text, members in sorted(groups.items(), key=lambda item: -len(item[1])):
        print(f"{len(members):4} ({sum(one.get('ngspice') == 'runs' for one in members)})  {text}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("distribution", type=Path, help="unpacked source archive of ngspice")
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--ngspice", default=os.environ.get("NGSPICE"), help="also run ngspice")
    parser.add_argument("--jobs", type=int, default=6)
    parser.add_argument("--seconds", type=float, default=12, help="time limit of Ohmic for one netlist")
    parser.add_argument("--ngspice-seconds", type=float, default=60)
    parser.add_argument("--output", type=Path, help="write all results as JSON")
    options = parser.parse_args()
    options.ohmic = str(Path(options.ohmic).resolve())
    with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as home:
        options.top = Path(folder)
        for part in ("examples", "tests"):
            shutil.copytree(options.distribution / part, options.top / part)
        decks = list(find_decks(options.top))
        with ThreadPoolExecutor(options.jobs) as pool:
            results = list(pool.map(lambda deck: survey(deck, options, home), decks))
    if options.output:
        options.output.write_text(json.dumps(results, indent=1))
    report(results)


if __name__ == "__main__":
    main()
