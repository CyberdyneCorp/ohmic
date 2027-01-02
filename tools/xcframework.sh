#!/usr/bin/env bash
# Makes Ohmic.xcframework: the static library for macOS, iOS and the simulator of iOS, all for Apple
# silicon, with the headers and a module map for Swift. It needs macOS with Xcode, and the targets:
#
#   rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim
#   tools/xcframework.sh
#
# The result is in target/apple, with the licences that have to stay with every copy beside it.
# --dry-run prints the commands and does nothing. That works on every system.
set -euo pipefail

usage="usage: tools/xcframework.sh [--dry-run]"
is_dry=
case "${1-}" in
    "") ;;
    --dry-run) is_dry=1 ;;
    *)
        echo "$usage" >&2
        exit 2
        ;;
esac
if [ "$#" -gt 1 ]; then
    echo "$usage" >&2
    exit 2
fi

cd "$(dirname "${BASH_SOURCE[0]}")/.."
target=${CARGO_TARGET_DIR:-target}
out=$target/apple
interface=crates/ohmic-capi

# Prints a command, and runs it unless this is a dry run.
run() {
    printf '+'
    printf ' %q' "$@"
    printf '\n'
    if [ -z "$is_dry" ]; then
        "$@"
    fi
}

if [ -z "$is_dry" ] && ! xcodebuild -version; then
    echo "error: this needs Xcode; its command line tools alone cannot make an xcframework" >&2
    exit 2
fi

run rm -rf "$out/Ohmic.xcframework" "$out/headers" "$out/licences"
run mkdir -p "$out/headers" "$out/licences"
run cp "$interface/include/ohmic.h" "$interface/include/ohmic.hpp" \
    "$interface/apple/module.modulemap" "$out/headers"
run cp -R "$interface/THIRD-PARTY.md" "$interface/LICENSE-APACHE" "$interface/LICENSE-MIT" \
    "$interface/licenses" "$out/licences"
for models in bsim hicum hisim; do
    run mkdir "$out/licences/ohmic-$models"
    run cp "crates/ohmic-$models/NOTICE.md" "$out/licences/ohmic-$models"
done
# The notice of HICUM has its terms inside.
for models in bsim hisim; do
    run cp -R "crates/ohmic-$models/LICENSES" "$out/licences/ohmic-$models"
done

arguments=()
for system in aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim; do
    # Only the static library: the shared one would have to be linked and signed for each system.
    run cargo rustc --locked --release -p ohmic-capi --crate-type staticlib --target "$system"
    arguments+=(-library "$target/$system/release/libohmic_capi.a" -headers "$out/headers")
done
run xcodebuild -create-xcframework "${arguments[@]}" -output "$out/Ohmic.xcframework"
