#!/usr/bin/env python3
"""Tests of what `compare_openroad.py` does without Docker, a PDK or a simulator: `just test-tools`."""

import argparse
import contextlib
import io
import os
import resource
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).parent))
import compare_openroad as tool
import openroad_designs as designs

# A simulator that writes one point into the file behind -o or -r.
SIMULATOR = """#!{python}
import struct, sys
name = sys.argv[sys.argv.index("-o" if "-o" in sys.argv else "-r") + 1]
print("writes", name)
head = "Plotname: Transient Analysis\\nFlags: real\\nNo. Variables: 2\\nNo. Points: 1\\nVariables:\\n\\t0\\ttime\\ttime\\n\\t1\\tv(a)\\tvoltage\\nBinary:\\n"
open(name, "wb").write(head.encode() + struct.pack("<2d", 0.0, 1.0))
"""


def said(function, *args):
    text = io.StringIO()
    with contextlib.redirect_stdout(text):
        result = function(*args)
    return result, text.getvalue()


def waves_with(edges, end=10e-9):
    waves = tool.Waves.__new__(tool.Waves)
    waves.time, waves.edges = [0.0, end], edges
    return waves


class Simulations(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.work = Path(folder.name)
        (self.work / "layout").mkdir()
        (self.work / "layout/wires.spef").write_text("first")
        program = self.work / "simulator"
        program.write_text(SIMULATOR.replace("{python}", sys.executable))
        program.chmod(0o755)
        self.args = argparse.Namespace(
            work=self.work, suffix="", reuse=True, done=set(), jobs=1, design="counter", ohmic=str(program),
            platform=tool.PLATFORMS["sky130hd"],
        )  # fmt: skip

    def simulate(self):
        """What it prints: nothing if it takes the result that is there."""
        return said(tool.simulate, self.args, "deck", "* deck\n")[1]

    def test_memory_is_bounded_and_measured_on_linux_only(self):
        bound = [sys.executable, "-c", "import resource; print(resource.getrlimit(resource.RLIMIT_AS)[0])"]
        with mock.patch.object(tool, "LINUX", False):
            done, took = tool.limited(bound, self.work, 1)
        self.assertEqual(done.returncode, 0)
        self.assertEqual(int(done.stdout), resource.getrlimit(resource.RLIMIT_AS)[0])
        self.assertIn("memory not measured", took)
        if tool.LINUX:
            done, took = tool.limited(bound, self.work, 1)
            self.assertEqual(int(done.stdout), tool.MEMORY)
            self.assertIn(" MiB, ", took)

    def test_a_result_is_kept_until_the_layout_changes(self):
        self.assertIn("1 points", self.simulate())
        self.args.done.clear()
        self.assertEqual(self.simulate(), "")
        later = (self.work / "decks/deck.raw").stat().st_mtime + 10
        os.utime(self.work / "layout/wires.spef", (later, later))
        self.args.done.clear()
        self.assertIn("1 points", self.simulate())

    def test_an_unfinished_result_has_another_name(self):
        self.simulate()
        log = (self.work / "decks/deck.log").read_text()
        self.assertIn("writes deck.part.raw", log)
        self.assertEqual([path.name for path in (self.work / "decks").glob("*.raw")], ["deck.raw"])

    def test_nets_read_the_result_of_these_cycles(self):
        self.args.suffix = "_2"
        (self.work / "layout/wires.nets").write_text("a 1 0 10\n")
        net = tool.Net("a", 1e-15, [("a", "I"), ("u:A", "I")], [], [("a", "u:A", 10.0)])
        with (
            mock.patch.object(tool, "read_design", lambda _: tool.Design(["a"])),
            mock.patch.object(tool, "read_spef", lambda _: {"a": net}),
            mock.patch.object(tool, "simulate", lambda *_: ("", {})),
            mock.patch.object(tool, "read_plots", side_effect=tool.Unfinished) as read,
            self.assertRaises(tool.Unfinished),
        ):
            said(tool.nets, self.args)
        self.assertEqual(read.call_args[0][0].name, "nets_wires_c_2.raw")


class Comparisons(unittest.TestCase):
    def test_no_edges_are_no_crash(self):
        ours, theirs = waves_with({"a": [(5e-9, True)]}), waves_with({"a": [(5e-9, True)]}, end=1e-9)
        self.assertIn("no edges to compare", said(tool.compare_edges, "both", ours, theirs, 2e-9)[1])

    def registers(self, bits):
        """Checks the output `count[0]`, which is 0 V, against these bits of the source, one for each period."""
        design = tool.Design(["clk", "count[0]"])
        waves = tool.Waves.__new__(tool.Waves)
        waves.time, waves.supply, waves.levels = [0.0, 50e-9], 1.8, {"count[0]": [0.0, 0.0]}
        args = argparse.Namespace(bench=designs.BENCHES["counter"], period=2e-9, work=Path("."), wrong=[])
        with mock.patch.object(tool, "read_design", lambda _: design), mock.patch.object(tool, "expected", lambda *_: bits):
            start, text = said(tool.check_registers, args, "Ohmic", waves, {})
        return args.wrong, start, text

    def test_a_wrong_register_is_kept_for_the_end(self):
        self.assertEqual(self.registers(["0"] * 10)[0], [])
        self.assertEqual(self.registers(["0"] * 9 + ["1"])[0], ["Ohmic"])

    def test_it_says_when_registers_are_never_known(self):
        _, start, text = self.registers(["x", "x", "0"])
        self.assertAlmostEqual(start, 8e-9)
        self.assertNotIn("never knows", text)
        _, start, text = self.registers(["x"] * 10)
        self.assertEqual(start, 0.0)
        self.assertIn("never knows", text)


class Designs(unittest.TestCase):
    def test_instructions_have_the_codes_of_the_manual(self):
        # Worked out by hand from the formats in chapter 2 of the RISC-V manual.
        codes = [0xFFF00093, 0x12345137, 0x00100193, 0x00308233, 0x67812283]
        codes += [0x0012C333, 0x403203B3, 0x00331433, 0x0033A4B3, 0x06812E23]
        self.assertEqual([f"{code:08x}" for code in designs.PROGRAM], [f"{code:08x}" for code in codes])

    def test_inputs_change_after_the_edge(self):
        bench = designs.BENCHES["counter"]
        waves = designs.waves_of_inputs(bench, ["clk", "rst_n", "data[0]", "data[1]", "VDD"], 2e-9)
        self.assertEqual([level for _, level in waves["rst_n"]], [0, 1])
        self.assertAlmostEqual(waves["rst_n"][1][0], 2.4e-9)
        self.assertEqual([level for _, level in waves["data[0]"]], [0, 1])
        self.assertAlmostEqual(waves["data[0]"][1][0], 12.4e-9)
        self.assertEqual(set(waves), {"rst_n", "data[0]", "data[1]"})


if __name__ == "__main__":
    unittest.main()
