#!/usr/bin/env python3
"""Tests of how `test_apple.py` tells failures of Ohmic from those of Apple's tools, and of
`check_apple_archive.py`. They need neither macOS nor Xcode: `just test-tools`."""

import contextlib
import io
import json
import os
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).parent))
import check_apple_archive as archive
import test_apple as tool

RUNTIMES = {
    "runtimes": [
        {"identifier": "com.apple.CoreSimulator.SimRuntime.iOS-18-5", "version": "18.5", "isAvailable": True,
         "supportedDeviceTypes": [{"identifier": "phone", "productFamily": "iPhone"}, {"identifier": "pad", "productFamily": "iPad"}]},
        {"identifier": "com.apple.CoreSimulator.SimRuntime.iOS-9-3", "version": "9.3", "isAvailable": True,
         "supportedDeviceTypes": [{"identifier": "old", "productFamily": "iPad"}]},
        {"identifier": "com.apple.CoreSimulator.SimRuntime.iOS-26-2", "version": "26.2", "isAvailable": False},
        {"identifier": "com.apple.CoreSimulator.SimRuntime.tvOS-26-2", "version": "26.2", "isAvailable": True},
    ]
}  # fmt: skip


class Simulator(unittest.TestCase):
    """Runs the test for the simulator with tools that only pretend."""

    def setUp(self):
        self.calls = []
        # What each call gives if its command has these words.
        self.answers = {
            "runtimes": (0, "a warning\n" + json.dumps(RUNTIMES)),
            "create": (0, "THE-DEVICE\n"),
            "control-iphonesimulator": (0, "control\n"),
            "program-iphonesimulator": (0, "ohmic begins\nall good\n"),
        }

    def call(self, command, _seconds, **_options):
        words = [Path(part).name for part in command]
        self.calls.append(words)
        is_compiler = "clang" in words
        found = [answer for word, answer in self.answers.items() if word in words and not is_compiler]
        return found[0] if found else self.answers.get("clang", (0, "")) if is_compiler else (0, "")

    def outcome(self):
        """The exit code and what the test printed."""
        text = io.StringIO()
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(tool, "call", self.call):
            with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}), contextlib.redirect_stdout(text):
                os.environ.pop("GITHUB_STEP_SUMMARY", None)
                tests = tool.Tests(Path("target"), Path(folder))
                tests.one("the simulator of iOS", tests.simulator)
                code = tests.report()
        return code, text.getvalue()

    def test_the_newest_ipad_is_taken_and_deleted(self):
        code, printed = self.outcome()
        self.assertEqual(code, 0, printed)
        self.assertIn(["xcrun", "simctl", "create", "ohmic-test", "pad", "com.apple.CoreSimulator.SimRuntime.iOS-18-5"], self.calls)
        self.assertEqual(self.calls[-1], ["xcrun", "simctl", "delete", "THE-DEVICE"])

    def test_a_program_that_fails_is_a_failure_of_ohmic(self):
        for answer in [(1, "ohmic begins\nnot good\n"), (None, "stopped after 60 s"), (0, "")]:
            self.answers["program-iphonesimulator"] = answer
            code, printed = self.outcome()
            self.assertEqual(code, 1, printed)
            self.assertIn("::error title=Ohmic::", printed)
            self.assertEqual(self.calls[-1][2], "delete")

    def test_a_simulator_that_does_not_start_is_a_warning(self):
        for words in ["runtimes", "create", "bootstatus", "control-iphonesimulator"]:
            with self.subTest(words), mock.patch.dict(self.answers, {words: (1, "broken")}):
                code, printed = self.outcome()
                self.assertEqual(code, 0, printed)
                self.assertIn("::warning title=Apple's tools::", printed)
                self.assertIn("nothing of Ohmic ran in the simulator", printed)

    def test_a_compiler_that_compiles_nothing_is_a_failure_of_apple(self):
        self.answers["clang"] = (1, "no SDK")
        code, printed = self.outcome()
        self.assertEqual(code, 3, printed)
        self.assertIn("::error title=Apple's tools::", printed)


def library(platform, *symbols):
    """An archive with one object that has these symbols: names with a true value if it defines them."""
    texts, entries = b"\0", b""
    for name, is_defined in symbols:
        kind, section = (0x0F, 1) if is_defined else (0x01, 0)
        entries += struct.pack("<IBBHQ", len(texts), kind, section, 0, 0)
        texts += name.encode() + b"\0"
    commands = struct.pack("<6I", archive.BUILD_VERSION, 24, platform, 14 << 16, 0, 0)
    start = 32 + len(commands) + 24
    commands += struct.pack("<6I", archive.SYMBOLS, 24, start, len(symbols), start + len(entries), len(texts))
    head = struct.pack("<8I", 0xFEEDFACF, archive.ARM64, 0, 1, 2, len(commands), 0, 0)
    content = b"long.o\0\0" + head + commands + entries + texts
    return b"!<arch>\n" + f"{'#1/8':<16}{'':<32}{len(content):<10}`\n".encode() + content


class Archive(unittest.TestCase):
    def wrong(self, *symbols):
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()) as text:
            path = Path(folder) / "libohmic_capi.a"
            path.write_bytes(library(7, *symbols))
            return archive.check(path, {"ohmic_version"}), text.getvalue()

    def test_what_is_allowed(self):
        wrong, printed = self.wrong(("_ohmic_version", True), ("_abort", False))
        self.assertEqual(wrong, [])
        self.assertIn("the simulator of iOS 14.0 or later", printed)

    def test_what_is_forbidden(self):
        wrong, _ = self.wrong(("_ohmic_other", True), ("_exit", False), ("_dlopen", False))
        expected = ["it uses dlopen", "it uses exit", "ohmic_version is missing", "ohmic_other is not in ohmic.h"]
        self.assertEqual(wrong, expected)


if __name__ == "__main__":
    unittest.main()
