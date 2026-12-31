#!/usr/bin/env bash
# M5: 手工组 supertool-lite deb（与现有 super-tool 完全共存，不改动 build.sh）
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
BIN="$ROOT/../target/release/desktop-gpui"
ICON_SRC="$ROOT/../tauri/icons/128x128@2x.png"
STAGE="/tmp/supertool-lite-deb"
OUT="$ROOT/dist/SuperTool-Lite-0.11.11-linux-amd64.deb"

rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" "$STAGE/usr/bin" "$STAGE/usr/share/applications" "$STAGE/usr/share/icons/hicolor/256x256/apps"

install -m 0755 "$BIN" "$STAGE/usr/bin/supertool-lite"
cp "$ICON_SRC" "$STAGE/usr/share/icons/hicolor/256x256/apps/supertool-lite.png"
cat > "$STAGE/usr/share/applications/supertool-lite.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=SuperTool Lite
Comment=SuperTool Lite (GPUI verification build)
Exec=/usr/bin/supertool-lite
Terminal=false
Icon=supertool-lite
Categories=Development;System;
EOF

cat > "$STAGE/DEBIAN/control" <<'EOF'
Package: supertool-lite
Version: 0.11.11
Section: utils
Priority: optional
Architecture: amd64
Maintainer: SuperTool Lite <fufengyuan@users.noreply.github.com>
Depends: libc6, libgcc-s1, libvulkan1, libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, libxcb1
Description: SuperTool Lite - GPUI verification desktop shell
 Independent GPUI 0.3 + supertool-core verification build.
 Coexists with super-tool; uses isolated ~/.supertool-lite data directory.
EOF

mkdir -p "$ROOT/dist"
dpkg-deb --build --root-owner-group "$STAGE" "$OUT"
echo "DEB=$OUT"
