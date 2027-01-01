"""Runs the three programs on a layout and a schematic, each as its process kit says.

Ohmic reads the layout itself. Magic extracts it for Netgen, with the files of the kit for both. KLayout runs the
deck of the kit. All of them run as black boxes, in a folder of their own.
"""

import dataclasses
import json
import os
import pathlib
import re
import subprocess

MATCH, DIFFER, REFUSED, FAILED = "match", "differ", "refused", "failed"


@dataclasses.dataclass(eq=False)
class Kit:
    """Where the files of a process kit are, and what its programs call things."""

    root: pathlib.Path
    magic: str
    netgen: str
    klayout: str
    options: dict           # of the deck of KLayout
    is_micron: bool         # whether sizes in netlists are in micrometres without a unit


def kits(sky, gf, ihp):
    """The kits that are there. Each argument is the folder with `libs.tech`, or nothing."""
    found = {}
    if sky:
        found["sky130"] = Kit(
            sky, "magic/sky130A.magicrc", "netgen/sky130A_setup.tcl", "klayout/lvs/sky130.lvs",
            {"run_mode": "flat", "top_lvl_pins": "true", "purge_nets": "true", "combine": "true",
             "purge": "true", "schematic_simplify": "true", "top": "top_cell"}, True)
    if gf:
        found["gf180mcu"] = Kit(
            gf, "magic/gf180mcuD.magicrc", "netgen/gf180mcuD_setup.tcl", "klayout/tech/lvs/gf180mcu.lvs",
            {"run_mode": "flat", "metal_top": "11K", "mim_option": "B", "metal_level": "5LM", "poly_res": "1k",
             "mim_cap": "2", "verbose": "false", "spice_net_names": "true", "spice_comments": "false",
             "scale": "false", "schematic_simplify": "true", "net_only": "false", "top_lvl_pins": "true",
             "combine": "true", "purge": "true", "purge_nets": "true", "top": "topcell"}, False)
    if ihp:
        found["sg13g2"] = Kit(
            ihp, "magic/ihp-sg13g2.magicrc", "netgen/ihp-sg13g2_setup.tcl", "klayout/tech/lvs/sg13g2.lvs",
            {"run_mode": "flat", "disable_tap_extraction": "true", "top": "topcell"}, False)
    return found


@dataclasses.dataclass
class Programs:
    ohmic: str
    magic: str
    netgen: str
    klayout: str
    home: pathlib.Path
    libraries: str = ""
    seconds: int = 120
    threads: int = 1

    def run(self, command, folder, kit=None, log=None):
        """Runs a program with a home of its own. Returns its exit code, or nothing after the time limit."""
        environment = {"HOME": str(self.home), "PATH": "/usr/bin:/bin", "LD_LIBRARY_PATH": self.libraries}
        if kit:
            environment |= {"PDK_ROOT": str(kit.root.parent), "PDK": kit.root.name, "PDKPATH": str(kit.root)}
        out = folder / log
        with out.open("wb") as file:
            try:
                return subprocess.run(
                    command, cwd=folder, env=environment, stdin=subprocess.DEVNULL, stdout=file,
                    stderr=subprocess.STDOUT, timeout=self.seconds, check=False).returncode
            except subprocess.TimeoutExpired:
                return None

    def check_ohmic(self, folder, kit_name, layout, schematic, top, extra=()):
        code = self.run([self.ohmic, "lvs", str(layout), str(schematic), "--process", kit_name, "--layout-cell", top,
                         "--schematic-cell", top, *extra], folder, log="ohmic.log")
        return {0: MATCH, 3: DIFFER, 2: REFUSED}.get(code, FAILED)

    def extract_magic(self, folder, kit, layout, top):
        """The netlist that Magic finds in the layout, or nothing."""
        script = folder / "magic.tcl"
        script.write_text(f"""gds read {layout}
load {top}
select top cell
if {{[port first] == -1}} {{ port makeall }}
extract do local
extract all
ext2spice lvs
ext2spice -o {folder}/magic.spice
quit -noprompt
""")
        self.run([self.magic, "-dnull", "-noconsole", "-rcfile", str(kit.root / "libs.tech" / kit.magic), str(script)],
                 folder, kit, "magic.log")
        out = folder / "magic.spice"
        return out if out.exists() else None

    def check_netgen(self, folder, kit, layout, schematic, top):
        netlist = self.extract_magic(folder, kit, layout, top)
        if netlist is None:
            return FAILED
        self.run([self.netgen, "-batch", "lvs", f"{netlist} {top}", f"{schematic} {top}",
                  str(kit.root / "libs.tech" / kit.netgen), str(folder / "netgen.out"), "-json"], folder, kit, "netgen.log")
        return verdict_of_netgen((folder / "netgen.log").read_text(errors="replace"))

    def check_klayout(self, folder, kit, layout, schematic, top, substrate):
        options = {key: value for key, value in kit.options.items() if key != "top"}
        options |= {"input": layout, "schematic": schematic, "report": folder / "klayout.lvsdb",
                    "target_netlist": folder / "klayout.cir", kit.options["top"]: top, "thr": self.threads,
                    "lvs_sub": substrate}
        command = [self.klayout, "-b", "-r", str(kit.root / "libs.tech" / kit.klayout)]
        for key, value in options.items():
            command += ["-rd", f"{key}={value}"]
        self.run(command, folder, kit, "klayout.log")
        text = (folder / "klayout.log").read_text(errors="replace")
        if "Congratulations! Netlists match" in text:
            return MATCH
        return DIFFER if "Netlists don't match" in text else FAILED


def verdict_of_netgen(text):
    """Netgen says in the end whether the circuits match, and before it whether sizes and pins do."""
    final = text.rpartition("Final result:")[2]
    if not final:
        return FAILED
    if "Circuits match uniquely" in final and "Property errors were found" not in final \
            and "pin matching" not in final and "do not match" not in final:
        return MATCH
    if "Circuits match" in final and "errors" not in final and "fail" not in final.lower():
        return MATCH
    return DIFFER


def write_schematic(path, design, process, kit, style):
    """Writes the schematic as SPICE. `style` is "x" with devices as subcircuits, or "m" with elements."""
    unit = "" if kit.is_micron and style == "x" else "u"
    lines = ["* schematic", f".subckt {design.name} {' '.join(design.pins)}"]
    for at, device in enumerate(design.devices):
        name = process.models[device.model][0]
        letter = "X" if style == "x" else {"m": "M", "r": "R", "c": "C"}[device.kind]
        w, l = device.w * device.fingers / 1000, device.l / 1000
        nets, wide, long = device.nets, "w", "l"
        if device.kind == "r" and process.name == "sky130":
            nets = nets[:2]
        if device.kind == "r" and process.name == "gf180mcu" and style == "x":
            wide, long = "r_width", "r_length"
        if device.kind == "c" and style == "m":
            # The deck for KLayout has its own name for it, with the plates in another order.
            lines.append(f"C{at} {nets[1]} {nets[0]} {2e-15 * w * l:g} sky130_fd_pr__model__cap_mim")
            continue
        lines.append(f"{letter}{at} {' '.join(nets)} {name} {wide}={w:.6g}{unit} {long}={l:.6g}{unit}")
    path.write_text("\n".join([*lines, ".ends", ""]))
    return path


def report_of(folder):
    return json.loads((folder / "ohmic.json").read_text())


def defined_cells(path):
    """The names of the subcircuits in a netlist."""
    return re.findall(r"(?im)^\.subckt\s+(\S+)", path.read_text(errors="replace"))


def environment_libraries():
    return os.environ.get("LVS_LIBRARIES", "")
