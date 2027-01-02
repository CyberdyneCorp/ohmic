#!/usr/bin/env python3
"""Run programs with the libraries that `tools/xcframework.sh` has made, on macOS with Xcode.

    tools/test_apple.py             # everything
    tools/test_apple.py --no-simulator

1. Looks at the three libraries with `tools/check_apple_archive.py`.
2. Compiles the examples in C and C++ for macOS with the static library, and compares what they print with the guide.
3. Compiles and runs the program in Swift that the guide shows.
4. Links crates/ohmic-capi/tests/apple/program.c for iOS and for its simulator, and runs it in the simulator.

Before each of Apple's tools has to do something with Ohmic, it does the same with a program that has nothing to do with
Ohmic. If that fails, the fault is not ours. So each failure is one of two kinds, which the messages tell apart:

    Ohmic: ...           the exit code is 1
    Apple's tools: ...   the exit code is 3, if there is no failure of Ohmic

No simulator, or one that does not start in time, is only a warning, and the last lines say that nothing ran in it.
"""

import argparse
import contextlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INTERFACE = ROOT / "crates/ohmic-capi"
C_FLAGS = ["-std=c99", "-Wall", "-Wextra", "-Werror"]
CPP_FLAGS = ["-std=c++20", "-Wall", "-Wextra", "-Werror"]
# Old enough for every iPad that can have iPadOS, which began with 13.
IOS, SIMULATOR = ("iphoneos", "arm64-apple-ios13.0"), ("iphonesimulator", "arm64-apple-ios14.0-simulator")
CONTROL = '#include <stdio.h>\nint main(void) { printf("control\\n"); return 0; }\n'
SWIFT_CONTROL = 'print("control")\n'
# Seconds. The first call of simctl and the first start of a new simulator can take minutes on a slow machine.
COMPILING, RUNNING, LISTING, STARTING = 120, 60, 120, 240


class AppleFailure(Exception):
    """One of Apple's tools does not work, whatever Ohmic does."""


class NoSimulator(Exception):
    """There is no simulator, or it does not start."""


class OhmicFailure(Exception):
    """Ohmic does not do what it should."""


def call(command, seconds, **options):
    """The exit code of a command and all that it printed. It is stopped after so many seconds."""
    print("+", *command, flush=True)
    try:
        ran = subprocess.run(
            [str(part) for part in command], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=seconds,
            encoding="utf-8", errors="replace", check=False, **options,
        )  # fmt: skip
    except subprocess.TimeoutExpired:
        return None, f"stopped after {seconds} s"
    except OSError as error:
        return None, str(error)
    return ran.returncode, ran.stdout


def must(failure, what, command, seconds, **options):
    """What a command printed. If it fails, that is a failure of this kind."""
    code, printed = call(command, seconds, **options)
    if code != 0:
        raise failure(f"{what} (exit code {code}):\n{printed.strip()}")
    return printed


def in_the_guide(name):
    """What the guide says that an example prints."""
    guide = (ROOT / "docs/library/c.md").read_text(encoding="utf-8")
    source = (INTERFACE / "examples" / name).read_text(encoding="utf-8")
    after = guide.split(f"```{name.rsplit('.', 1)[1]}\n{source}```\n\nIt prints:\n\n```text\n")[1]
    return after.split("```")[0]


class Tests:
    def __init__(self, target, work):
        self.target, self.work = target, work
        self.headers = target / "apple/headers"
        self.failures, self.notes = [], []

    def library(self, system):
        return self.target / system / "release/libohmic_capi.a"

    def one(self, name, test):
        """Runs one test, and notes what came out."""
        print(f"\n== {name}", flush=True)
        try:
            test()
        except (AppleFailure, OhmicFailure, NoSimulator) as error:
            kind = "Ohmic" if isinstance(error, OhmicFailure) else "Apple's tools"
            print(f"{kind}: {error}", flush=True)
            self.failures.append((type(error), f"{kind}: {name}: {str(error).splitlines()[0]}"))
        else:
            self.notes.append(f"good: {name}")

    def archives(self):
        systems = ["aarch64-apple-darwin", "aarch64-apple-ios", "aarch64-apple-ios-sim"]
        command = [sys.executable, ROOT / "tools/check_apple_archive.py", *map(self.library, systems)]
        print(must(OhmicFailure, "the libraries are not as they should be", command, COMPILING))

    def framework(self):
        """The framework has the three libraries with their headers."""
        made = self.target / "apple/Ohmic.xcframework"
        for kind in ["macos-arm64", "ios-arm64", "ios-arm64-simulator"]:
            for file in ["libohmic_capi.a", "Headers/ohmic.h", "Headers/module.modulemap"]:
                if not (made / kind / file).is_file():
                    raise OhmicFailure(f"{made.name} has no {kind}/{file}")

    def control(self, sdk, system=()):
        """A program without Ohmic, to see whether the tools work."""
        source, program = self.work / "control.c", self.work / f"control-{sdk}"
        source.write_text(CONTROL, encoding="utf-8")
        command = ["xcrun", "--sdk", sdk, "clang", *system, source, "-o", program]
        must(AppleFailure, f"cannot compile an empty program for {sdk}", command, COMPILING)
        return program

    def examples(self):
        must(AppleFailure, "an empty program does not run", [self.control("macosx")], RUNNING)
        wrong = []
        for source in sorted((INTERFACE / "examples").glob("*.c*")):
            program, is_c = self.work / source.stem, source.suffix == ".c"
            compiler = ["clang", *C_FLAGS] if is_c else ["clang++", *CPP_FLAGS]
            command = ["xcrun", "--sdk", "macosx", *compiler, "-I", self.headers, source]
            command += [self.library("aarch64-apple-darwin"), "-o", program]
            must(OhmicFailure, f"cannot compile {source.name}", command, COMPILING)
            # Some of them read other examples of the repository.
            code, printed = call([program], RUNNING, cwd=ROOT)
            if code != 0 or printed != in_the_guide(source.name):
                wrong.append(source.name)
                print(f"{source.name} ends with {code} and prints:\n{printed}")
        if wrong:
            raise OhmicFailure(f"not as in the guide: {', '.join(wrong)}")

    def swift(self):
        source, program = self.work / "main.swift", self.work / "swift"
        source.write_text(SWIFT_CONTROL, encoding="utf-8")
        compiler = ["xcrun", "--sdk", "macosx", "swiftc"]
        must(AppleFailure, "cannot compile an empty program in Swift", [*compiler, source, "-o", program], COMPILING)
        command = [*compiler, "-I", self.headers, INTERFACE / "apple/main.swift"]
        command += [self.library("aarch64-apple-darwin"), "-o", program]
        must(OhmicFailure, "cannot compile the program in Swift", command, COMPILING)
        printed = must(OhmicFailure, "the program in Swift fails", [program], RUNNING)
        if printed != "ends at 4.966 V\n":
            raise OhmicFailure(f"the program in Swift prints {printed!r}")

    def link(self, system, name):
        """Links the program for iOS or its simulator."""
        sdk, target = system
        self.control(sdk, ["-target", target])
        program = self.work / f"program-{sdk}"
        command = ["xcrun", "--sdk", sdk, "clang", "-target", target, *C_FLAGS, "-I", self.headers]
        command += [INTERFACE / "tests/apple/program.c", self.library(name), "-o", program]
        must(OhmicFailure, f"cannot link the program for {sdk}", command, COMPILING)
        return program

    def simulator(self):
        program = self.link(SIMULATOR, "aarch64-apple-ios-sim")
        with started_simulator() as device:
            spawn = ["xcrun", "simctl", "spawn", device]
            printed = must(NoSimulator, "an empty program does not run in the simulator",
                           [*spawn, self.work / "control-iphonesimulator"], RUNNING)  # fmt: skip
            if "control" not in printed:
                raise NoSimulator("the simulator does not pass on what a program prints")
            # A program in the simulator can read the files of the computer.
            command = [*spawn, program, INTERFACE / "tests/apple"]
            printed = must(OhmicFailure, "the program fails in the simulator", command, RUNNING)
            print(printed)
            if not printed.rstrip().endswith("all good"):
                raise OhmicFailure("the program in the simulator did not reach its end")

    def report(self):
        """Prints what came out, also for the page of the run on GitHub, and returns the exit code."""
        lines = [*self.notes, *(text for _, text in self.failures)]
        print("\n" + "\n".join(lines))
        if os.environ.get("GITHUB_ACTIONS") == "true":
            for kind, text in self.failures:
                level = "warning" if kind is NoSimulator else "error"
                print(f"::{level} title={text.split(':')[0]}::{text}")
        if os.environ.get("GITHUB_STEP_SUMMARY"):
            with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as page:
                page.writelines(f"- {line}\n" for line in lines)
        kinds = {kind for kind, _ in self.failures}
        if NoSimulator in kinds:
            print("nothing of Ohmic ran in the simulator")
        return 1 if OhmicFailure in kinds else 3 if AppleFailure in kinds else 0


def newest_simulator():
    """The identifiers of the newest iOS that is installed, and of an iPad for it, or else an iPhone."""
    command = ["xcrun", "simctl", "list", "--json", "runtimes"]
    code, printed = call(command, LISTING)
    try:
        all_runtimes = json.loads(printed[printed.index("{") :])["runtimes"]
    except (ValueError, KeyError) as error:
        raise NoSimulator(f"simctl does not list its systems (exit code {code}): {printed[:300]}") from error
    runtimes = [one for one in all_runtimes if one.get("isAvailable") and ".iOS-" in one["identifier"]]
    numbers = lambda one: [int(part) for part in one["version"].split(".")]  # noqa: E731
    for runtime in sorted(runtimes, key=numbers, reverse=True):
        devices = runtime.get("supportedDeviceTypes", [])
        devices = sorted(devices, key=lambda one: one.get("productFamily") != "iPad")
        if devices:
            return runtime["identifier"], devices[0]["identifier"]
    raise NoSimulator("no system for a simulator of iOS is installed")


@contextlib.contextmanager
def started_simulator():
    """A new simulator, which is deleted afterwards. Those of the user are left alone."""
    runtime, kind = newest_simulator()
    simctl = ["xcrun", "simctl"]
    command = [*simctl, "create", "ohmic-test", kind, runtime]
    device = must(NoSimulator, "cannot make a simulator", command, RUNNING).split()[-1]
    try:
        # It starts the simulator if need be, and waits until it is ready.
        must(NoSimulator, "the simulator does not start", [*simctl, "bootstatus", device, "-b"], STARTING)
        yield device
    finally:
        call([*simctl, "shutdown", device], RUNNING)
        call([*simctl, "delete", device], RUNNING)


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--target", type=Path, default=Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target"))
    parser.add_argument("--no-simulator", action="store_true", help="link the program for the simulator, but do not run it")
    args = parser.parse_args(arguments)
    with tempfile.TemporaryDirectory() as folder:
        tests = Tests(args.target.resolve(), Path(folder).resolve())
        tests.one("the libraries", tests.archives)
        tests.one("the xcframework", tests.framework)
        tests.one("the examples on macOS", tests.examples)
        tests.one("the program in Swift on macOS", tests.swift)
        tests.one("linking for iOS", lambda: tests.link(IOS, "aarch64-apple-ios"))
        if args.no_simulator:
            tests.one("linking for the simulator of iOS", lambda: tests.link(SIMULATOR, "aarch64-apple-ios-sim"))
        else:
            tests.one("the simulator of iOS", tests.simulator)
        return tests.report()


if __name__ == "__main__":
    sys.exit(main())
