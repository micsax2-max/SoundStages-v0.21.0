#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

export PATH="/opt/homebrew/bin:$HOME/.cargo/bin:$PATH"
export RUSTC_WRAPPER=""

VERSION="0.21.0"
CACHE_TARGET="${CARGO_TARGET_DIR:-$HOME/cache/cargo-targets}"
OUT_DIR="$ROOT_DIR/target/release"
mkdir -p "$OUT_DIR"

echo "==> 1/3 Building & packaging macOS Apple Silicon (aarch64-apple-darwin)..."
cargo build --offline --release --target aarch64-apple-darwin -p soundcraft
cp "$CACHE_TARGET/aarch64-apple-darwin/release/SoundStages" "$OUT_DIR/SoundStages"
cp "$CACHE_TARGET/aarch64-apple-darwin/release/SoundStages" "$OUT_DIR/SoundStages-macos-aarch64"
cargo packager --release --target aarch64-apple-darwin -f app,dmg
if [ -d "$OUT_DIR/SoundStages.app" ]; then
    rm -rf "$OUT_DIR/SoundStages-macOS-AppleSilicon.app"
    mv "$OUT_DIR/SoundStages.app" "$OUT_DIR/SoundStages-macOS-AppleSilicon.app"
    (cd "$OUT_DIR" && rm -f "SoundStages-${VERSION}-macOS-AppleSilicon.zip" && zip -qry "SoundStages-${VERSION}-macOS-AppleSilicon.zip" "SoundStages-macOS-AppleSilicon.app")
fi

echo "==> 2/3 Building & packaging macOS Intel (x86_64-apple-darwin)..."
cargo build --offline --release --target x86_64-apple-darwin -p soundcraft
cp "$CACHE_TARGET/x86_64-apple-darwin/release/SoundStages" "$OUT_DIR/SoundStages"
cp "$CACHE_TARGET/x86_64-apple-darwin/release/SoundStages" "$OUT_DIR/SoundStages-macos-x86_64"
cargo packager --release --target x86_64-apple-darwin -f app,dmg
if [ -d "$OUT_DIR/SoundStages.app" ]; then
    rm -rf "$OUT_DIR/SoundStages-macOS-Intel.app"
    mv "$OUT_DIR/SoundStages.app" "$OUT_DIR/SoundStages-macOS-Intel.app"
    (cd "$OUT_DIR" && rm -f "SoundStages-${VERSION}-macOS-Intel.zip" && zip -qry "SoundStages-${VERSION}-macOS-Intel.zip" "SoundStages-macOS-Intel.app")
fi

echo "==> 3/3 Building & packaging Windows x64 (x86_64-pc-windows-gnu)..."
cargo zigbuild --offline --release --target x86_64-pc-windows-gnu -p soundcraft
cp "$CACHE_TARGET/x86_64-pc-windows-gnu/release/SoundStages.exe" "$OUT_DIR/SoundStages.exe"
cargo packager --release --target x86_64-pc-windows-gnu -f nsis || true

# Also build a self-contained portable Windows x64 zip with exe + AI models + docs
WIN_PORTABLE="$OUT_DIR/SoundStages-${VERSION}-Windows-x64-portable"
rm -rf "$WIN_PORTABLE" "$OUT_DIR/SoundStages-${VERSION}-Windows-x64-portable.zip"
mkdir -p "$WIN_PORTABLE/assets/models"
cp "$OUT_DIR/SoundStages.exe" "$WIN_PORTABLE/SoundStages.exe"
cp "$ROOT_DIR/assets/models/wuerfel_10m_q8.mai" "$WIN_PORTABLE/assets/models/"
cp "$ROOT_DIR/assets/models/wuerfel_piano_10m_q8.mai" "$WIN_PORTABLE/assets/models/"
cp "$ROOT_DIR/README.md" "$ROOT_DIR/LICENSE-MIT" "$ROOT_DIR/LICENSE-APACHE" "$ROOT_DIR/ATTRIBUTION.md" "$WIN_PORTABLE/"
(cd "$OUT_DIR" && zip -qry "SoundStages-${VERSION}-Windows-x64-portable.zip" "SoundStages-${VERSION}-Windows-x64-portable")
rm -rf "$WIN_PORTABLE"

echo ""
echo "==> Packaged SoundStages release artifacts in $OUT_DIR:"
ls -lh "$OUT_DIR"
