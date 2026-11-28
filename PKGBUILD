# Maintainer: Loader №8 Contributors
pkgname=loader-no-8
pkgver=0.3.0
pkgrel=1
pkgdesc="Lightweight desktop media downloader and local format converter powered by yt-dlp and ffmpeg"
arch=('x86_64')
license=('custom:WTFPL')
depends=('webkit2gtk-4.1' 'gtk3' 'libayatana-appindicator' 'openssl' 'yt-dlp' 'ffmpeg')
makedepends=('rust' 'cargo' 'nodejs' 'npm' 'base-devel')
options=('!lto')

build() {
  local _builddir="${srcdir}/${pkgname}-build"
  rm -rf "${_builddir}"
  mkdir -p "${_builddir}"

  # Stage local repository sources cleanly into $srcdir/$pkgname-build
  # (safely avoids recursion when $srcdir defaults to $startdir/src)
  tar -C "${startdir}" \
    --exclude="./pkg" \
    --exclude="./src/${pkgname}-build" \
    --exclude="./node_modules" \
    --exclude="./dist" \
    --exclude="./src-tauri/target" \
    --exclude="./.git" \
    --exclude="./*.pkg.tar*" \
    -cf - . | tar -C "${_builddir}" -xf -

  cd "${_builddir}"
  export CARGO_TARGET_DIR="${_builddir}/src-tauri/target"

  npm install
  npx tauri build --no-bundle
}

package() {
  local _builddir="${srcdir}/${pkgname}-build"

  # 1. Install standalone release binary
  install -Dm755 \
    "${_builddir}/src-tauri/target/release/${pkgname}" \
    "${pkgdir}/usr/bin/${pkgname}"

  # 2. Install hicolor icons (32x32, 128x128, 256x256)
  install -Dm644 \
    "${_builddir}/src-tauri/icons/32x32.png" \
    "${pkgdir}/usr/share/icons/hicolor/32x32/apps/${pkgname}.png"
  install -Dm644 \
    "${_builddir}/src-tauri/icons/128x128.png" \
    "${pkgdir}/usr/share/icons/hicolor/128x128/apps/${pkgname}.png"
  install -Dm644 \
    "${_builddir}/src-tauri/icons/128x128@2x.png" \
    "${pkgdir}/usr/share/icons/hicolor/256x256/apps/${pkgname}.png"

  # 3. Generate and install XDG desktop entry (Wayland / Hyprland compatible)
  install -dm755 "${pkgdir}/usr/share/applications"
  cat > "${pkgdir}/usr/share/applications/${pkgname}.desktop" << 'EOF'
[Desktop Entry]
Type=Application
Version=1.5
Name=Loader №8
GenericName=Media Downloader & Converter
Comment=Lightweight desktop media downloader and local format converter
Exec=loader-no-8
Icon=loader-no-8
Terminal=false
Categories=AudioVideo;Network;
StartupWMClass=loader-no-8
Keywords=downloader;yt-dlp;ffmpeg;converter;video;audio;
EOF
  chmod 644 "${pkgdir}/usr/share/applications/${pkgname}.desktop"

  # 4. Install MIT license per Arch packaging conventions
  install -Dm644 \
    "${_builddir}/LICENSE" \
    "${pkgdir}/usr/share/licenses/${pkgname}/LICENSE"
}
