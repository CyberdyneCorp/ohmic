#!/usr/bin/env python3
"""Compare the netlists that Ohmic makes of KiCad's schematics with those that KiCad exports.

    python3 tools/compare_kicad.py --ohmic target/release/ohmic board.kicad_sch folder/

Of a folder it takes every schematic with a project beside it. For each one, KiCad's program exports the simulation netlist
and the list of nets. The simulation netlists must have the same parts with the same nodes, models and values, and the
same statements. The lists of nets must have the same nets with the same pins and names, also of symbols without a model.
Run it again with each new version of KiCad.

`--kicad` names the program, `kicad-cli` or `kicad.kicad-cli` of the snap. `--work` is a folder that KiCad may write to; the
snap cannot see hidden folders of the home folder. KiCad's own files are read where they are.

Some differences are known and right, and are not reported, but for one:

- KiCad does not write the analyses of its workbook, which Ohmic adds if the drawing has none.
- KiCad does not write which program's models the project asks for. Ohmic adds `.options dialect=`.
- KiCad forgets the name of the source that measures the current for a switch.
- A pin that all units of a symbol share stands once for each unit in the nodes of a subcircuit.
- The law of a resistor, capacitor or inductor has no braces, so that no program can read it.
- An ideal line is an `O` with a model `LTRA`, whose L and C give the Z0 and TD that Ohmic writes in a `T`.
- A switch gets its state `1` even if the drawing has none, which ngspice reads as nothing.
- Ohmic writes `_` for the signs `=;{}'"` in a net, which KiCad leaves as they are.
- KiCad writes `Q1.BC547` for a model whose library it cannot read, and `U1.CHIP` for a pin of an IBIS file. These parts are
  counted, but not compared.
- KiCad writes a line even for a symbol without a model. Ohmic stops there, and only the nets are compared.
- What follows `;` in a value, such as `47R;1W`, is a comment for ngspice, and Ohmic leaves it out.
- A net with two names joins, in KiCad, nets of other sheets and pins of sheets that have the second one. Ohmic does not. This is
  the one that is reported. Ohmic warns of such nets (W1504).
- A source whose value shows its parameters, `${SIM.PARAMS}`, has them twice.
"""

import argparse
import json
import re
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

MARKS = {"slash": "/", "space": " ", "brace": "{", "colon": ":", "backslash": "\\", "lt": "<", "gt": ">", "dblquote": '"', "tab": "\t", "return": "\n"}
WAVES = {"sin", "pulse", "exp", "am", "sffm"}
SCALES = {"t": 1e12, "g": 1e9, "meg": 1e6, "k": 1e3, "m": 1e-3, "u": 1e-6, "n": 1e-9, "p": 1e-12, "f": 1e-15, "a": 1e-18}
NUMBER = re.compile(r"([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(meg|[tgkmunpfa])?[a-z]*", re.IGNORECASE)
TOKEN = re.compile(r'"[^"]*"|\{[^}]*\}|[()=,]|[^\s()=,]+')
STATEMENT = re.compile(r"^\.(model|include|title|end)\b", re.IGNORECASE)


def expression(text):
    """The nested lists of KiCad's files."""
    stack = [[]]
    for found in re.finditer(r'\(|\)|"((?:[^"\\]|\\.)*)"|[^\s()"]+', text):
        word = found[0]
        if word == "(":
            stack.append([])
        elif word == ")":
            done = stack.pop()
            stack[-1].append(done)
        else:
            stack[-1].append(re.sub(r"\\(.)", r"\1", found[1]) if word[0] == '"' else word)
    return stack[0][0]


def number(word):
    """A number as one value however it is written, and any other word as it is."""
    found = NUMBER.fullmatch(word)
    if not found:
        return word.strip('"').lower()
    return f"{float(found[1]) * SCALES.get((found[2] or '').lower(), 1.0):.9g}"


def lines_of(text):
    """The statements with their continuations. A script stays as it is."""
    lines = []
    for line in text.splitlines():
        if line.startswith("+") and lines:
            lines[-1] += " " + line[1:]
        elif line.strip() and not line.startswith("*"):
            lines.append(line.strip())
    return lines


def words(text):
    """The words with each value beside its name, sorted, because the order of parameters means nothing."""
    plain, named, rest = [], [], TOKEN.findall(text)
    while rest:
        word = rest.pop(0)
        if rest[:1] == ["="]:
            value = rest[1] if len(rest) > 1 else ""
            rest = rest[2:]
            named.append(f"{word.lower()}={number(value)}")
        elif word not in "(),":
            plain.append(number(word))
    # KiCad writes `DC dc 1` for a source whose value begins with it.
    plain = [word for index, word in enumerate(plain) if index == 0 or (word, plain[index - 1]) != ("dc", "dc")]
    return without_defaults(plain, named)


def without_defaults(plain, named):
    """The same value has the same words: `r={5}` is `5`, and zeros at the end of a waveform mean nothing."""
    if named and plain and plain[0][0] in "rlc":
        value = next((word for word in named if word.startswith((f"{plain[0][0]}=",))), None)
        if value:
            named.remove(value)
            plain.append(value.partition("=")[2])
    plain = [number(word[1:-1]) if NUMBER.fullmatch(word[1:-1]) and word[0] == "{" else word for word in plain]
    start = next((index for index, word in enumerate(plain) if word in WAVES), None)
    if start is not None:
        end = next((index for index, word in enumerate(plain) if index > start and word == "ac"), len(plain))
        while end > start and plain[end - 1] == "0":
            end -= 1
            del plain[end]
    return plain + sorted(named)


def unread(elements):
    """The parts whose model has the name of the part before it."""
    return {ref for name, group in elements.items() for ref in (name, name[1:]) if any(word.startswith(ref + ".") for found in group for word in found[1:])}


def is_same_with_shared_pins(kicad, ohmic):
    """Whether KiCad's element has the nodes of Ohmic's, and some of them again."""
    pin = lambda word: re.sub(r"^unconnected-_(\w+?)[a-z]?-", r"unconnected-_\1-", word)
    seen, rest = set(), list(ohmic)
    for word in kicad:
        if rest and pin(word) == pin(rest[0]):
            rest.pop(0)
        elif pin(word) not in seen:
            return False
        seen.add(pin(word))
    return not rest


def is_same_law(name, kicad, ohmic):
    """Whether these are `r1 a b 1k*v ( x )`, as KiCad writes it, and `r1 a b {1k*v(x)}`."""
    joined = lambda group: re.sub(r"[{}() ]", "", "".join("".join(found) for found in group))
    return name[0] in "rcl" and joined(kicad) == joined(ohmic)


def is_same_line(kicad, ohmic, models):
    """Whether KiCad's `O` with a lossless model is the line `T` of Ohmic."""
    if kicad[0][:1] != "o" or ohmic[0][:1] != "t" or kicad[1:5] != ohmic[1:5]:
        return False
    given = dict(word.split("=") for word in models.get(kicad[5], [])[2:] if "=" in word)
    own = dict(word.split("=") for word in ohmic[5:] if "=" in word)
    try:
        z0, delay = float(own["z0"]), float(own["td"])
        near = [abs(float(given[key]) - value) <= 1e-6 * abs(value) for key, value in (("l", z0 * delay), ("c", delay / z0))]
        return all(near) and float(given["r"]) == float(given["g"]) == 0
    except (KeyError, ValueError):
        return False


def netlist(text, folder):
    """Elements and models by name, and a count of everything else."""
    elements, models, others = {}, {}, Counter()
    lines = lines_of(text)
    for index, line in enumerate(lines):
        if line.startswith("/") and index + 1 < len(lines):
            # KiCad forgets the name of the source that the next line, a switch, refers to.
            line = next((word for word in lines[index + 1].split() if word.startswith("V__")), "?") + " " + line
        if line.startswith(".options dialect="):
            continue
        # KiCad's symbol shows the parameters of the source as its value.
        if line[0].isalpha():
            line = line.partition(";")[0]
        found = words(re.sub(r"\bDC (ac=\S+)(?= AC\b)", "", line))
        if line[0] in "SsWw" and found[-1] in ("1", "on"):
            found.pop()
        if line.lower().startswith(".model"):
            models[found[1]] = [found[0], *found[1:]]
        elif line.lower().startswith(".include"):
            if re.search(r"/kicad/[\d.]+/ibis/", line):
                continue  # What KiCad made of an IBIS file.
            path = line.split(None, 1)[1].strip('"')
            others[f".include {(folder / path).resolve()}"] += 1
        elif not line.startswith(".") and line[0].isalpha():
            elements.setdefault(found[0], []).append(found)
        elif not STATEMENT.match(line):
            others[" ".join(found)] += 1
    return elements, models, others


def netlist_differences(kicad, ohmic, folder):
    """What differs between two netlists for the simulation."""
    (theirs, their_models, their_others), (ours, our_models, our_others) = (netlist(text, folder) for text in (kicad, ohmic))
    found, lines = [], set()
    skipped = unread(theirs)
    of_skipped = {"v__" + ref for ref in skipped}
    is_skipped = lambda name: name in skipped or name[1:] in skipped or name.rpartition("_")[0] in of_skipped
    theirs, ours = ({name: group for name, group in side.items() if not is_skipped(name)} for side in (theirs, ours))
    for name in sorted({*theirs, *ours}):
        left, right = theirs.get(name, []), ours.get(name, [])
        is_shared = name[0] == "x" and len(left) == len(right) == 1 and is_same_with_shared_pins(left[0], right[0])
        if left != right and not is_shared and not is_same_law(name, left, right):
            found.append((name, left, right))
    # The same reference begins with another letter for a line.
    for name, left, _ in list(found):
        twin = next((entry[0] for entry in found if entry[0] in ("t" + name[1:], name[1:]) and entry[2]), None)
        match = next((entry for entry in found if entry[0] == twin), None)
        if name[0] == "o" and left and match and is_same_line(left[0], match[2][0], their_models):
            found = [entry for entry in found if entry[0] not in (name, twin)]
            lines.add(left[0][5])
    found += [(f".model {name}", their_models.get(name), our_models.get(name)) for name in sorted({*their_models, *our_models})
              if name not in lines and their_models.get(name) != our_models.get(name)]
    # KiCad repeats the statements of a sheet for each of its uses.
    found += [("statement", line, None) for line in sorted({*their_others} - {*our_others})]
    found += [("statement", None, line) for line in sorted({*our_others} - {*their_others})]
    return found


def plain(name):
    """The name of a net with the signs that KiCad writes as marks."""
    return re.sub(r"\{(\w+)\}", lambda mark: MARKS.get(mark[1], mark[0]), name)


def net_differences(kicad, ohmic):
    """What differs between KiCad's netlist for boards and the list of `ohmic netlist --nets`."""
    theirs, ours = {}, {}
    for net in next(part for part in expression(kicad) if part[0] == "nets")[1:]:
        fields = [part for part in net if isinstance(part, list)]
        pins = [dict(value[:2] for value in part[1:]) for part in fields if part[0] == "node"]
        name = next(part[1] for part in fields if part[0] == "name")
        theirs[plain(name)] = frozenset(f"{pin['ref']}.{pin['pin']}" for pin in pins)
    for line in ohmic.splitlines():
        name, pins = line.rsplit("\t", 1)
        ours[plain(name)] = frozenset(pins.split(" "))
    return [(name, sorted(theirs.get(name, ())), sorted(ours.get(name, ()))) for name in sorted({*theirs, *ours}) if theirs.get(name) != ours.get(name)]


def workbook(path):
    """The statements of the workbook of a project, as `netlist` counts them."""
    try:
        project = json.loads(path.with_suffix(".kicad_pro").read_text())
        book = json.loads((path.parent / project["schematic"]["ngspice"]["workbook_filename"]).read_text())
        return {" ".join(words(line)) for tab in book["tabs"] for command in tab["commands"] for line in command.splitlines()}
    except (OSError, ValueError, KeyError, TypeError):
        return set()


class Programs:
    """Runs both programs on one schematic."""

    def __init__(self, options, work):
        self.ohmic, self.kicad, self.work = options.ohmic, options.kicad, work

    def exported(self, path, kind):
        """What KiCad exports, or its message."""
        output = self.work / f"export.{kind}"
        output.unlink(missing_ok=True)
        done = subprocess.run([self.kicad, "sch", "export", "netlist", "--format", kind, "-o", output, path], capture_output=True, text=True, timeout=300)
        return (output.read_text(), "") if output.is_file() else (None, (done.stdout + done.stderr).strip())

    def own(self, path, *options):
        """What Ohmic makes of it, or its messages."""
        output = self.work / "ohmic.cir"
        output.unlink(missing_ok=True)
        done = subprocess.run([self.ohmic, "netlist", path, "-o", output, *options], capture_output=True, text=True, timeout=300)
        return (output.read_text(), done.stderr) if output.is_file() else (None, done.stderr.strip())

    def compare(self, path):
        """The status of one schematic, its size, and the lines that explain the status."""
        lines, summary, is_different = [], [], False
        for kind, options, differences in (("spice", [], None), ("kicadsexpr", ["--nets"], net_differences)):
            (kicad, trouble), (ohmic, messages) = self.exported(path, kind), self.own(path, *options)
            if kicad is None:
                return "KICAD FAILS", "", trouble.splitlines()[-2:]
            errors = [line for line in messages.splitlines() if line.startswith("error")] if ohmic is None else []
            if errors and all(line.startswith("error[E1506]") for line in errors):
                summary.append(f"{len(errors)} symbols without a model")
                continue
            if ohmic is None:
                lines += [f"{kind}: Ohmic stops", *errors]
                is_different = True
                continue
            found = differences(kicad, ohmic) if differences else netlist_differences(kicad, ohmic, path.resolve().parent)
            known = workbook(path)
            found = [entry for entry in found if not (entry[0] == "statement" and entry[2] in known)]
            lines += [f"{kind}: {name}\n        KiCad {left}\n        Ohmic {right}" for name, left, right in found]
            is_different |= bool(found)
            if differences is None:
                elements = netlist(kicad, path.parent)[0]
                count = len(unread(elements))
                summary.append(f"{sum(map(len, elements.values()))} elements" + (f" ({count} not compared)" if count else ""))
            else:
                summary.append(f"{len(ohmic.splitlines())} nets")
        return ("different" if is_different else "ok"), ", ".join(summary), lines


def schematics(paths):
    """The first sheets among files and folders."""
    for path in map(Path, paths):
        if path.is_dir():
            yield from (file.with_suffix(".kicad_sch") for file in sorted(path.rglob("*.kicad_pro")) if file.with_suffix(".kicad_sch").is_file())
        else:
            yield path


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("schematics", nargs="+", help="schematics, or folders with projects")
    parser.add_argument("--ohmic", default="target/release/ohmic", help="path of the Ohmic program")
    parser.add_argument("--kicad", default=shutil.which("kicad-cli") or shutil.which("kicad.kicad-cli") or "kicad-cli", help="KiCad's program")
    parser.add_argument("--work", type=Path, help="folder for what both programs write [default: a temporary one]")
    options = parser.parse_args()
    statuses = Counter()
    with tempfile.TemporaryDirectory(dir=options.work) as work:
        programs = Programs(options, Path(work))
        for path in schematics(options.schematics):
            status, summary, lines = programs.compare(path)
            statuses[status] += 1
            print(f"{status:11}  {path}  {summary}", flush=True)
            for line in lines:
                print(f"    {line}")
    print(", ".join(f"{count} {status}" for status, count in statuses.items()))
    return 0 if set(statuses) == {"ok"} else 1


if __name__ == "__main__":
    sys.exit(main())
