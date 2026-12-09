#!/bin/zsh
# Builds the Rust core, regenerates the Swift bindings, builds the SwiftUI app and installs
# ~/Applications/OpenCanvas.app (ad hoc signed). Build output stays outside the repo.
# Pipeline adapted from OpenBoard by Igor Syrbu (MIT): https://github.com/igorsyrbu/openboard
#
# Usage: ./build.sh            release build, install
#        ./build.sh --debug    debug Swift build (Rust core is always release), install
#        ./build.sh --open     install, then (re)start the app
#        ./build.sh --clean    remove build output and stop
set -euo pipefail
here=${0:A:h}
cd "$here"

name=OpenCanvas
version=${VERSION:-0.1.0}
config=release
[[ " $* " == *" --debug "* ]] && config=debug
scratch="$HOME/Library/Developer/$name/build"
rust_lib=target/aarch64-apple-darwin/release/libopencanvas_core

if [[ " $* " == *" --clean "* ]]; then
  cargo clean --quiet
  rm -rf "$scratch" Sources/OpenCanvasCore/OpenCanvasCore.swift Sources/OpenCanvasCoreFFI/include/OpenCanvasCoreFFI.h
  echo "cleaned"
  exit 0
fi

copy_if_changed() {
  mkdir -p "${2:h}"
  cmp -s "$1" "$2" || cp "$1" "$2"
}

# Keep this Mac's paths (home folder, project folder) out of the shipped binary.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=$HOME/.rustup=/rustup --remap-path-prefix=$here=/src"
swift_maps=(-Xswiftc -file-prefix-map -Xswiftc "$here=/src")

echo "rust core"
generated=$(mktemp -d)
cargo build --release -p oc-ffi --lib --quiet
# The agent CLI and MCP server, shipped inside the app (Contents/MacOS/ocanvas).
cargo build --release -p oc-agent --bin ocanvas --quiet
# uniffi-bindgen finds crates/oc-ffi/uniffi.toml through the library's crate metadata.
cargo run --release --quiet -p oc-ffi --bin uniffi-bindgen -- \
  generate --library "$here/$rust_lib.dylib" --language swift --out-dir "$generated" > /dev/null
copy_if_changed "$generated/OpenCanvasCore.swift" Sources/OpenCanvasCore/OpenCanvasCore.swift
copy_if_changed "$generated/OpenCanvasCoreFFI.h" Sources/OpenCanvasCoreFFI/include/OpenCanvasCoreFFI.h
rm -rf "$generated"

echo "swift app ($config)"
bin="$scratch/$config/$name"
# SwiftPM does not track the Rust archive, so force a relink when it changed.
[[ -f "$bin" && "$rust_lib.a" -nt "$bin" ]] && rm -f "$bin"
build_log=$(mktemp)
if ! swift build -c "$config" --product "$name" --scratch-path "$scratch" "${swift_maps[@]}" > "$build_log" 2>&1; then
  grep -E "error|warning:" "$build_log" | grep -v "^\[" || tail -40 "$build_log"
  rm -f "$build_log"
  echo "build failed"
  exit 1
fi
grep -E "warning:" "$build_log" | grep -v -e "search path '/Library/Developer/CommandLineTools/Developer" || true
rm -f "$build_log"

app="$HOME/Applications/$name.app"
mkdir -p "$HOME/Applications"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/$name"
cp target/aarch64-apple-darwin/release/ocanvas "$app/Contents/MacOS/ocanvas"
sed -e "s/__VERSION__/$version/" -e "s/__BUILD__/$(date +%Y%m%d%H%M)/" Info.plist.in > "$app/Contents/Info.plist"
xattr -cr "$app"
codesign --force --sign "${SIGN_IDENTITY:--}" "$app/Contents/MacOS/ocanvas" 2>&1 | grep -v "replacing existing signature" || true
codesign --force --sign "${SIGN_IDENTITY:--}" "$app" 2>&1 | grep -v "replacing existing signature" || true
echo "installed $app ($(du -sh "$app" | cut -f1))"

if [[ " $* " == *" --open "* ]]; then
  osascript -e "quit app \"$name\"" 2>/dev/null || true
  sleep 0.5
  open "$app"
fi
