#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

NO_BUILD=0
for arg in "$@"; do
  case "$arg" in
    --no-build) NO_BUILD=1 ;;
    *)
      echo "Option inconnue : $arg" >&2
      echo "Usage : $0 [--no-build]" >&2
      exit 1
      ;;
  esac
done

if [ "$NO_BUILD" -eq 0 ]; then
  echo "==> Compilation release de noos-flasher..."
  cargo build --release --locked
fi

if [ ! -f target/release/noos-flasher ]; then
  echo "Erreur : target/release/noos-flasher introuvable." >&2
  exit 1
fi

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
export LINUXDEPLOY_OUTPUT_VERSION="$VERSION"

APPDIR="$ROOT_DIR/AppDir"
rm -rf "$APPDIR"

mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/32x32/apps" \
  "$APPDIR/usr/share/icons/hicolor/64x64/apps" \
  "$APPDIR/usr/share/icons/hicolor/128x128/apps" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/icons/hicolor/512x512/apps" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps"

install -Dm755 target/release/noos-flasher "$APPDIR/usr/bin/noos-flasher"
install -Dm644 packaging/io.github.chomiam.NoosFlasher.desktop \
  "$APPDIR/usr/share/applications/io.github.chomiam.NoosFlasher.desktop"
install -Dm644 assets/icons/noos-flasher-32.png \
  "$APPDIR/usr/share/icons/hicolor/32x32/apps/io.github.chomiam.NoosFlasher.png"
install -Dm644 assets/icons/noos-flasher-64.png \
  "$APPDIR/usr/share/icons/hicolor/64x64/apps/io.github.chomiam.NoosFlasher.png"
install -Dm644 assets/icons/noos-flasher-128.png \
  "$APPDIR/usr/share/icons/hicolor/128x128/apps/io.github.chomiam.NoosFlasher.png"
install -Dm644 assets/icons/noos-flasher-256.png \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps/io.github.chomiam.NoosFlasher.png"
install -Dm644 assets/icons/noos-flasher-256.png \
  "$APPDIR/io.github.chomiam.NoosFlasher.png"
install -Dm644 assets/icons/noos-flasher-256.png \
  "$APPDIR/.DirIcon"
install -Dm644 assets/icons/noos-flasher-512.png \
  "$APPDIR/usr/share/icons/hicolor/512x512/apps/io.github.chomiam.NoosFlasher.png"
install -Dm644 assets/icons/noos-flasher.svg \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps/io.github.chomiam.NoosFlasher.svg"

LINUXDEPLOY_BIN="$ROOT_DIR/target/linuxdeploy-x86_64.AppImage"
if [ ! -x "$LINUXDEPLOY_BIN" ]; then
  echo "==> Téléchargement de linuxdeploy..."
  mkdir -p "$ROOT_DIR/target"
  curl -fLsS -o "$LINUXDEPLOY_BIN" \
    "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage"
  chmod +x "$LINUXDEPLOY_BIN"
fi

echo "==> Génération de l'AppImage (v${VERSION})..."
APPIMAGE_EXTRACT_AND_RUN=1 "$LINUXDEPLOY_BIN" \
  --appdir "$APPDIR" \
  --output appimage \
  --desktop-file "$APPDIR/usr/share/applications/io.github.chomiam.NoosFlasher.desktop" \
  --icon-file "$ROOT_DIR/assets/icons/noos-flasher-512.png"

rm -rf "$APPDIR"
echo "==> AppImage générée avec succès :"
ls -lh "$ROOT_DIR"/Noos_Flasher-*.AppImage
