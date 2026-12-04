#!/usr/bin/env bash
# Build the titan-lcd Debian package from the current source tree.
#
# Usage: build-deb.sh <deb-version> <output-dir>
#
# Expected to run from the repository root inside a Debian 12 (bookworm)
# container with Rust 1.100.1 and the fontconfig/freetype development
# headers installed. The resulting binary therefore targets glibc >= 2.36,
# which covers Debian 12 and Ubuntu 24.04 and later.
#
# The output directory receives:
#   titan-lcd_<version>_amd64.deb
#   SHA256SUMS
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <deb-version> <output-dir>" >&2
  exit 2
fi

DEB_VERSION="$1"
OUTPUT_DIR="$2"
PKG_NAME="titan-lcd"
ARCH="amd64"

case "$DEB_VERSION" in
  *[!A-Za-z0-9.+~_-]*)
    echo "invalid deb version: $DEB_VERSION" >&2
    exit 2
    ;;
  "")
    echo "empty deb version" >&2
    exit 2
    ;;
esac

mkdir -p "$OUTPUT_DIR"
OUTPUT_DIR="$(cd "$OUTPUT_DIR" && pwd)"
REPO_ROOT="$(pwd)"

PKG_ROOT="$(mktemp -d)"
cleanup() { rm -rf "$PKG_ROOT"; }
trap cleanup EXIT

echo "Building $PKG_NAME $DEB_VERSION from $REPO_ROOT"
cargo build --release --locked

install -Dm755 target/release/titan-lcd "$PKG_ROOT/usr/bin/titan-lcd"
install -Dm644 README.md "$PKG_ROOT/usr/share/doc/$PKG_NAME/README.md"
install -Dm644 LICENSE "$PKG_ROOT/usr/share/doc/$PKG_NAME/copyright"
install -Dm644 config.example.toml "$PKG_ROOT/usr/share/$PKG_NAME/config.example.toml"

# Runtime libraries the release binary is linked against. NVIDIA support is a
# runtime dlopen fallback and is therefore not a dependency. `gdctl` is only
# needed for the optional GNOME output setup, so it is a Recommends.
DEPENDS="libc6 (>= 2.36), libgcc-s1, libfontconfig1, libfreetype6"

mkdir -p "$PKG_ROOT/DEBIAN"
cat > "$PKG_ROOT/DEBIAN/control" <<EOF
Package: $PKG_NAME
Version: $DEB_VERSION
Section: utils
Priority: optional
Architecture: $ARCH
Maintainer: Alvaro Suarez <alvaro.suarez2212@gmail.com>
Homepage: https://github.com/suarez605/titan-lcd
Depends: $DEPENDS
Recommends: mutter-common-bin
Description: Widget panel for the Corsair Titan LCD
 Fullscreen clock and sensor dashboard for the Corsair iCUE LINK
 Titan II RX LCD screen on Linux.
EOF

# GitHub release asset names cannot contain `~`, so the package filename
# replaces it with `-`. The Debian `Version` field keeps the `~` so apt orders
# development builds before the final release
# (0.1.0~dev.1-1 < 0.1.0~dev.2-1 < 0.1.0-1).
FILE_VERSION="${DEB_VERSION//\~/-}"

DEB_FILE="$OUTPUT_DIR/${PKG_NAME}_${FILE_VERSION}_${ARCH}.deb"
dpkg-deb --build --root-owner-group "$PKG_ROOT" "$DEB_FILE"

dpkg-deb --info "$DEB_FILE"
dpkg-deb --contents "$DEB_FILE"

(
  cd "$OUTPUT_DIR"
  sha256sum "${PKG_NAME}_${FILE_VERSION}_${ARCH}.deb" > SHA256SUMS
  sha256sum -c SHA256SUMS
)

echo "Wrote $DEB_FILE and $OUTPUT_DIR/SHA256SUMS"
