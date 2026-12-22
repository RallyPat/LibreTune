#!/usr/bin/env bash
# Install what LibreTune needs to build: Rust, and on Linux the system
# libraries GPUI and the serial port need.
#
#   scripts/setup-dev.sh          # both
#   scripts/setup-dev.sh --libs   # Linux: only the system libraries (CI)
#
# Windows: install the Visual Studio Build Tools yourself (CONTRIBUTING.md).
set -euo pipefail

sudo=()
[ "$(id -u)" -eq 0 ] || sudo=(sudo)

apt_packages=(
  build-essential pkg-config clang cmake file patchelf
  libudev-dev libssl-dev
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev
  libfontconfig-dev libvulkan1
)
dnf_packages=(
  gcc gcc-c++ make pkgconf-pkg-config clang cmake file patchelf
  systemd-devel openssl-devel
  libxkbcommon-devel libxkbcommon-x11-devel wayland-devel libX11-devel libxcb-devel
  fontconfig-devel vulkan-loader
)
pacman_packages=(
  base-devel clang cmake file patchelf
  systemd-libs openssl
  libxkbcommon libxkbcommon-x11 wayland libx11 libxcb
  fontconfig vulkan-icd-loader
)

# Mirrors hang now and then: a time limit and three tries.
retry() {
  local try
  for try in 1 2 3; do
    "$@" && return 0
    echo "Failed (try $try of 3): $*" >&2
    sleep $((try * 10))
  done
  return 1
}

install_libs() {
  if command -v apt-get >/dev/null; then
    retry ${sudo[@]+"${sudo[@]}"} timeout 120 apt-get update -y
    retry ${sudo[@]+"${sudo[@]}"} timeout 900 env DEBIAN_FRONTEND=noninteractive \
      apt-get install -y --no-install-recommends "${apt_packages[@]}"
  elif command -v dnf >/dev/null; then
    retry ${sudo[@]+"${sudo[@]}"} dnf install -y "${dnf_packages[@]}"
  elif command -v pacman >/dev/null; then
    retry ${sudo[@]+"${sudo[@]}"} pacman -S --needed --noconfirm "${pacman_packages[@]}"
  else
    echo "No apt, dnf or pacman here. Install these, or what your system calls them:" >&2
    printf '  %s\n' "${apt_packages[@]}" >&2
    exit 1
  fi
}

case "$(uname -s)" in
  Linux) install_libs ;;
  Darwin) xcode-select -p >/dev/null 2>&1 || xcode-select --install ;;
esac
[ "${1:-}" = "--libs" ] && exit 0

if ! command -v cargo >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  echo "Rust is installed. Open a new terminal, or run: . \"\$HOME/.cargo/env\""
fi
echo "Ready. Start LibreTune with: cargo run -p libretune-gpui"
