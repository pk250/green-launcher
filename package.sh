#!/usr/bin/env bash
# 打包 Windows 版：launcher.exe + apps/ 示例 + README → dist/green-launcher/
set -euo pipefail
cd "$(dirname "$0")"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/workspace/tools/rustup}"
export CARGO_HOME="${CARGO_HOME:-$HOME/workspace/tools/cargo}"
export PATH="$HOME/workspace/tools/bin:$CARGO_HOME/bin:$PATH"

cargo xwin build --release --target x86_64-pc-windows-msvc

rm -rf dist/green-launcher
mkdir -p dist/green-launcher/apps/ExampleApp dist/green-launcher/data
cp target/x86_64-pc-windows-msvc/release/launcher.exe dist/green-launcher/
cp apps/ExampleApp/manifest.toml.example dist/green-launcher/apps/ExampleApp/
cp README.md dist/green-launcher/
echo "打包完成：dist/green-launcher/launcher.exe"
ls -lh dist/green-launcher/launcher.exe
