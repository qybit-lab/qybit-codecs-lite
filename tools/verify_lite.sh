#!/usr/bin/env bash
# Execute from any directory. Keep build artifacts on an executable filesystem.
set -euo pipefail
qy_plugin_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$qy_plugin_root"
qy_cargo=(cargo "+${QY_TOOLCHAIN:-1.97.0}")
export QY_FFMPEG_REQUIRED=1
"${qy_cargo[@]}" fmt --all -- --check
"${qy_cargo[@]}" clippy --locked --workspace --all-targets -- -D warnings
"${qy_cargo[@]}" test --locked --workspace
"${qy_cargo[@]}" run --locked -p qy-codecs-lite-desktop --example assemble
"${qy_cargo[@]}" build --locked -p qy-codec-alac -p qy-codec-aac -p qy-codec-mp3 -p qy-codec-mp4 -p qy-codecs-lite --target thumbv7em-none-eabihf
"${qy_cargo[@]}" clippy --locked -p qy-codec-alac -p qy-codec-aac -p qy-codec-mp3 -p qy-codec-mp4 -p qy-codecs-lite --target thumbv7em-none-eabihf -- -D warnings
"${qy_cargo[@]}" build --locked -p qy-codecs-lite --no-default-features --target thumbv7em-none-eabihf
for qy_features in base aifc alac aac mp3 wav flac aiff; do
    "${qy_cargo[@]}" build --locked -p qy-codecs-lite --no-default-features --features "$qy_features" --target thumbv7em-none-eabihf
done
# CLI and native GUI both call the upstream application libraries.
"${qy_cargo[@]}" clippy --locked -p qybit-lite --features gui --all-targets -- -D warnings
"${qy_cargo[@]}" build --locked -p qybit-lite --features gui --bins
# All upstream crates above are resolved from the same immutable v0.2.0 Git source.
# Base regression fixture snapshots are test-only and carry source hashes.
