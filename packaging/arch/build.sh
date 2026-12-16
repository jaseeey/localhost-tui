#!/bin/sh
# Builds the Arch Linux package of a version from its release archive, beside that archive:
# build.sh 0.1.0 localhost-tui-x86_64-linux.tar.gz
set -eu

version=$1
archive=$(realpath "$2")
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
# makepkg uses this copy instead of downloading it.
cp "$archive" "$folder/localhost-tui-x86_64-linux.tar.gz"
checksum=$(sha256sum "$archive" | cut -d ' ' -f 1)
sed "s/^pkgver=.*/pkgver=$version/; s/^sha256sums=.*/sha256sums=('$checksum')/" "$(dirname "$0")/PKGBUILD" \
    > "$folder/PKGBUILD"
if [ "$(id -u)" = 0 ]; then
    # makepkg refuses to run as root, which a container does.
    chown -R nobody "$folder"
    setpriv --reuid nobody --regid nobody --clear-groups env HOME="$folder" sh -c 'cd "$1" && makepkg' sh "$folder"
else
    (cd "$folder" && makepkg)
fi
cp "$folder"/localhost-tui-bin-*.pkg.tar.zst "$(dirname "$archive")/localhost-tui-x86_64.pkg.tar.zst"
