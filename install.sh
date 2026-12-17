#!/bin/sh
# Installs the latest release of localhost-tui in ~/.local/bin, or the release given, such as v0.1.0.
set -eu

main() {
    releases=https://github.com/jaseeey/localhost-tui/releases
    folder=$HOME/.local/bin
    [ "$(uname -s)" = Linux ] || fail "there are only downloads for Linux. Build it from source instead."
    [ "$(uname -m)" = x86_64 ] || fail "there is no download for $(uname -m). Build it from source instead."
    for tool in curl tar sha256sum; do
        command -v "$tool" >/dev/null || fail "it needs $tool, which isn't installed."
    done
    archive=localhost-tui-x86_64-linux.tar.gz
    if [ $# -gt 0 ]; then
        downloads=$releases/download/$1
    else
        downloads=$releases/latest/download
    fi
    temporary=$(mktemp -d)
    trap 'rm -rf "$temporary"' EXIT
    download "$archive"
    download SHA256SUMS
    (cd "$temporary" && grep " $archive\$" SHA256SUMS | sha256sum -c - >/dev/null 2>&1) ||
        fail "the download is damaged: its checksum is wrong."
    tar -xzf "$temporary/$archive" -C "$temporary" localhost-tui
    mkdir -p "$folder"
    # Copied beside the old one and then renamed, so an update can replace it while it runs.
    cp "$temporary/localhost-tui" "$folder/.localhost-tui.new"
    chmod 755 "$folder/.localhost-tui.new"
    mv -f "$folder/.localhost-tui.new" "$folder/localhost-tui"
    echo "Installed $("$folder/localhost-tui" --version) in $folder."
    case :$PATH: in
        *":$folder:"*) echo "Run it with: localhost-tui" ;;
        *) echo "$folder isn't on your PATH. Add it, or run $folder/localhost-tui" ;;
    esac
}

download() {
    curl -fsSL --proto '=https' -o "$temporary/$1" "$downloads/$1" || fail "couldn't download $downloads/$1"
}

fail() {
    echo "localhost-tui: $1" >&2
    exit 1
}

# Last, so a script that was cut short while downloading does nothing.
main "$@"
