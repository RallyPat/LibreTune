#!/usr/bin/env bash
# Build LibreTune and its installers for this system, into dist/.
#
#   scripts/package.sh                          # every installer for this system
#   scripts/package.sh --target x86_64-apple-darwin
#   scripts/package.sh --version 0.2.0          # stamp a version (releases, nightlies)
#   scripts/package.sh --portable               # Windows: only the bare .exe
#   scripts/package.sh --formats deb            # only these of the system's formats
#
# Makes:
#   Linux    AppImage, .deb
#   macOS    .dmg, .zip of the app, .app.tar.gz (what the updater downloads)
#   Windows  -setup.exe (NSIS), .msi (WiX), -portable.exe
#
# With CARGO_PACKAGER_SIGN_PRIVATE_KEY set, each file the updater can install
# gets a .sig beside it (see CONTRIBUTING.md, Release Builds).
#
# Needs cargo-packager: cargo install cargo-packager --version 0.11.8 --locked
set -euo pipefail
cd "$(dirname "$0")/.."

target="$(rustc -vV | sed -n 's/^host: //p')"
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
out=dist
portable=0
formats=""
while [ $# -gt 0 ]; do
  case "$1" in
    --target) target="$2"; shift 2 ;;
    --version) version="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    --formats) formats="$2"; shift 2 ;;
    --portable) portable=1; shift ;;
    -h | --help) sed -n '2,20p' "$0"; exit 0 ;;
    *) echo "package.sh: unknown option $1" >&2; exit 2 ;;
  esac
done

# The packager is a native Windows program: give it C:/… paths there.
native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi; }
root="$(native "$PWD")"
target_dir="$(cargo metadata --no-deps --format-version 1 | sed 's/.*"target_directory":"\([^"]*\)".*/\1/; s/\\\\/\//g')"
bin="$target_dir/$target/release"
work="$target_dir/package/$target"
rm -rf "$work"
mkdir -p "$work" "$out"

echo "==> LibreTune $version for $target"
# The app shows this version and compares it with the newest release's.
LIBRETUNE_VERSION="$version" cargo build --release --locked -p libretune-gpui --target "$target"

arch="${target%%-*}"
case "$arch" in
  x86_64) short=x64; deb=amd64 ;;
  aarch64) short=aarch64; deb=arm64 ;;
  *) short="$arch"; deb="$arch" ;;
esac

package() { # package <formats>
  sed -e "s|@VERSION@|$version|g" -e "s|@TARGET@|$target|g" -e "s|@ROOT@|$root|g" \
    -e "s|@OUT@|$work|g" -e "s|@BIN@|$bin|g" packaging/Packager.toml.in >"$work/Packager.toml"
  # Signing is done below, on the files as they are released.
  env -u CARGO_PACKAGER_SIGN_PRIVATE_KEY cargo packager --config "$work/Packager.toml" --formats "$1"
}

# The AppImage starts through AppRun, which cargo-packager 0.11.8 downloads as
# 0764: only its owner could run the result, and appimagetool refuses it. The
# packager uses the copy already in its cache, so put a 0755 one there.
readable_apprun() {
  local dir="${XDG_CACHE_HOME:-$HOME/.cache}/.cargo-packager/AppImage"
  local file="$dir/AppRun-$arch"
  mkdir -p "$dir"
  if [ ! -f "$file" ]; then
    curl -fsSL --retry 3 -o "$file.part" \
      "https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-$arch"
    mv "$file.part" "$file"
  fi
  chmod 755 "$file"
}

made=()
take() { # take <glob> <name in dist/>
  local IFS= files # a path with a space stays one path
  # shellcheck disable=SC2206 # the glob is the point
  files=($1)
  [ "${#files[@]}" -eq 1 ] && [ -f "${files[0]}" ] || {
    echo "package.sh: expected one file for $1, got: ${files[*]}" >&2
    exit 1
  }
  cp "${files[0]}" "$out/$2"
  made+=("$out/$2")
}
updatable=()

case "$target" in
  *-linux-*)
    formats="${formats:-appimage,deb}"
    case ",$formats," in *,appimage,*) readable_apprun ;; esac
    package "$formats"
    case ",$formats," in *,appimage,*)
      take "$work/*.AppImage" "LibreTune_${version}_$deb.AppImage"
      updatable+=("$out/LibreTune_${version}_$deb.AppImage") ;;
    esac
    case ",$formats," in *,deb,*) take "$work/*.deb" "LibreTune_${version}_$deb.deb"
      updatable+=("$out/LibreTune_${version}_$deb.deb") ;;
    esac
    ;;
  *-apple-darwin)
    package "${formats:-app,dmg}"
    # The app keeps its extended attributes and signature in both.
    (cd "$work" && ditto -c -k --keepParent LibreTune.app app.zip &&
      COPYFILE_DISABLE=1 tar czf app.tar.gz LibreTune.app)
    take "$work/app.zip" "LibreTune_$target.zip"
    take "$work/app.tar.gz" "LibreTune_$target.app.tar.gz"
    updatable+=("$out/LibreTune_$target.app.tar.gz")
    case ",${formats:-app,dmg}," in *,dmg,*) take "$work/*.dmg" "LibreTune_${version}_$short.dmg" ;; esac
    ;;
  *-windows-*)
    take "$bin/libretune.exe" LibreTune-portable.exe
    updatable+=("$out/LibreTune-portable.exe")
    if [ "$portable" -eq 0 ]; then
      formats="${formats:-nsis,wix}"
      package "$formats"
      case ",$formats," in *,nsis,*) take "$work/*-setup.exe" "LibreTune_${version}_$short-setup.exe"
        updatable+=("$out/LibreTune_${version}_$short-setup.exe") ;;
      esac
      case ",$formats," in *,wix,*) take "$work/*.msi" "LibreTune_${version}_${short}_en-US.msi"
        updatable+=("$out/LibreTune_${version}_${short}_en-US.msi") ;;
      esac
    fi
    ;;
  *) echo "package.sh: no installers for $target" >&2; exit 1 ;;
esac

if [ -n "${CARGO_PACKAGER_SIGN_PRIVATE_KEY:-}" ]; then
  for f in ${updatable[@]+"${updatable[@]}"}; do
    cargo packager signer sign "$f"
    made+=("$f.sig")
  done
fi

echo "==> Made:"
ls -lh "${made[@]}"
