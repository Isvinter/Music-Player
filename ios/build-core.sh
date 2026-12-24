#!/bin/bash
# Builds the Rust core for iPhone and simulator and generates its Swift
# interface. Run it after every change below crates/.
set -euo pipefail

cd "$(dirname "$0")/.."
export IPHONEOS_DEPLOYMENT_TARGET=18.0
targets=(aarch64-apple-ios aarch64-apple-ios-sim)

for target in "${targets[@]}"; do
    cargo build -p player_ffi --lib --release --target "$target"
done

generated=ios/Generated
rm -rf "$generated"
mkdir -p "$generated/headers"
library=target/aarch64-apple-ios-sim/release/libplayer_ffi.a
bindgen() {
    cargo run -q -p player_ffi --features bindgen --bin uniffi-bindgen-swift -- "$@"
}
bindgen --swift-sources "$library" "$generated"
bindgen --headers "$library" "$generated/headers"
bindgen --modulemap --module-name player_ffiFFI --modulemap-filename module.modulemap "$library" "$generated/headers"

arguments=()
for target in "${targets[@]}"; do
    arguments+=(-library "target/$target/release/libplayer_ffi.a" -headers "$generated/headers")
done
xcodebuild -create-xcframework "${arguments[@]}" -output "$generated/PlayerCore.xcframework"
