#!/usr/bin/env python3
"""Look at static libraries for Apple systems, on any system and without Apple's tools.

    tools/check_apple_archive.py target/aarch64-apple-ios/release/libohmic_capi.a ...

Prints for each library the system and its oldest version, and what the library needs from the system. The exit code
is 1 if it has other functions than ohmic.h, or needs something that ends the process, starts others, or makes or loads
machine code. `abort` is allowed: the standard library of Rust calls it when the memory runs out.
"""

import re
import struct
import sys
from pathlib import Path

HEADER = Path(__file__).parent.parent / "crates/ohmic-capi/include/ohmic.h"
ARM64 = 0x0100000C
SYSTEMS = {1: "macOS", 2: "iOS", 7: "the simulator of iOS"}
# Load commands of Mach-O: symbols, the oldest iOS in the old form, and system with version in the new one.
SYMBOLS, OLDEST_IOS, BUILD_VERSION = 0x2, 0x25, 0x32

FORBIDDEN = {
    "_exit", "__exit", "_quick_exit", "_kill", "_raise", "_fork", "_vfork", "_system", "_popen", "_execv", "_execve",
    "_execvp", "_posix_spawn", "_posix_spawnp", "_mprotect", "_pthread_jit_write_protect_np",
    "_sys_icache_invalidate", "_dlopen", "_dlsym", "_signal", "_sigaction", "_mkstemp", "_tmpfile", "_getpwuid_r",
}  # fmt: skip


def members(archive):
    """The names and contents of the files in an archive."""
    if archive[:8] != b"!<arch>\n":
        raise ValueError("this is not a static library")
    at = 8
    while at < len(archive):
        name, size = archive[at : at + 16].decode().strip(), int(archive[at + 48 : at + 58])
        content = archive[at + 60 : at + 60 + size]
        if name.startswith("#1/"):
            length = int(name[3:])
            name, content = content[:length].rstrip(b"\0").decode(), content[length:]
        yield name, content
        at += 60 + size + size % 2


def version(number):
    return f"{number >> 16}.{number >> 8 & 255}"


def read_object(content):
    """The system with its oldest version, and the names that an object defines for others and needs."""
    magic, processor, _, _, commands = struct.unpack_from("<5I", content)
    if (magic, processor) != (0xFEEDFACF, ARM64):
        raise ValueError("an object is not Mach-O for 64-bit ARM")
    system, defined, needed, at = None, set(), set(), 32
    for _ in range(commands):
        command, size = struct.unpack_from("<2I", content, at)
        if command == BUILD_VERSION:
            platform, oldest = struct.unpack_from("<2I", content, at + 8)
            system = (SYSTEMS.get(platform, f"platform {platform}"), version(oldest))
        elif command == OLDEST_IOS:
            system = ("iOS", version(struct.unpack_from("<I", content, at + 8)[0]))
        elif command == SYMBOLS:
            first, count, texts, _ = struct.unpack_from("<4I", content, at + 8)
            for index in range(count):
                name, kind, _, _, value = struct.unpack_from("<IBBHQ", content, first + 16 * index)
                # Not those for debuggers, nor those inside of the object or the library.
                if kind & 0xE0 or not kind & 0x01:
                    continue
                text = content[texts + name : content.index(b"\0", texts + name)].decode()
                if kind & 0x0E == 0 and value == 0:
                    needed.add(text)
                else:
                    defined.add((text, bool(kind & 0x10)))
        at += size
    return system, defined, needed


def check(path, functions):
    """Prints what a library is, and returns what is wrong with it."""
    systems, defined, needed = set(), set(), set()
    for name, content in members(Path(path).read_bytes()):
        if not name.startswith("__.SYMDEF"):
            system, here, there = read_object(content)
            systems.add(system)
            defined |= here
            needed |= there
    needed -= {name for name, _ in defined}
    exported = {name[1:] for name, is_private in defined if name.startswith("_ohmic_") and not is_private}
    print(f"{path}: {' and '.join(f'{name} {oldest} or later' for name, oldest in sorted(systems))}")
    print(f"  {len(exported)} functions of ohmic.h; needs from the system: {' '.join(sorted(needed))}")
    wrong = [f"it uses {name[1:]}" for name in sorted(needed & FORBIDDEN)]
    wrong += [f"{name} is missing" for name in sorted(functions - exported)]
    wrong += [f"{name} is not in ohmic.h" for name in sorted(exported - functions)]
    if len(systems) != 1:
        wrong.append("its objects are for different systems or versions")
    return wrong


def main(paths):
    if not paths or paths[0].startswith("-"):
        print(__doc__.strip())
        return 2
    header = re.sub(r"/\*.*?\*/", "", HEADER.read_text(encoding="utf-8"), flags=re.DOTALL)
    functions = set(re.findall(r"\b(ohmic_\w+)\(", header))
    wrong = [f"{path}: {what}" for path in paths for what in check(path, functions)]
    print("\n".join(f"error: {what}" for what in wrong) or "nothing is wrong")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
