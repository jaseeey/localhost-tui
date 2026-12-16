#!/usr/bin/env python3
"""Prints the licence notices of everything built into the released program.

It reads the licence files that come with each library's source, and fails if a library has none. It needs a Rust
toolchain from rustup, which includes the notices of the standard library.
"""

import html
import json
import re
import subprocess
from pathlib import Path

TARGET = "x86_64-unknown-linux-musl"
LICENSE_FILE = re.compile(r"(un)?licen[sc]e|copying|copyright|notice", re.IGNORECASE)
RULE = "=" * 80


def main():
    packages = built_in_packages()
    own_texts = {package["id"]: license_texts(package) for package in packages}
    users_by_text = {}
    for package in packages:
        texts = own_texts[package["id"]] or texts_of_same_repository(package, packages, own_texts)
        if not texts:
            raise SystemExit(f"notices.py: {package['name']} {package['version']} has no licence file.")
        for text in texts:
            users_by_text.setdefault(text, []).append(f"{package['name']} {package['version']} ({package['license']})")
    print("localhost-tui includes the software below, under these licences.")
    for text, users in users_by_text.items():
        print_notice("\n".join(users), text)
    print_notice("musl, the C library", (Path(__file__).parent / "musl-COPYRIGHT").read_text("utf-8"))
    print_notice("The Rust standard library", standard_library_notices())


def built_in_packages():
    """Every package the program depends on, leaving out those only its tests and build scripts use."""
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET]
    metadata = json.loads(subprocess.check_output(command))
    dependencies = {node["id"]: node["deps"] for node in metadata["resolve"]["nodes"]}
    root = metadata["resolve"]["root"]
    found, waiting = {root}, [root]
    while waiting:
        for dependency in dependencies[waiting.pop()]:
            is_built_in = any(kind["kind"] is None for kind in dependency["dep_kinds"])
            if is_built_in and dependency["pkg"] not in found:
                found.add(dependency["pkg"])
                waiting.append(dependency["pkg"])
    packages = [package for package in metadata["packages"] if package["id"] in found - {root}]
    return sorted(packages, key=lambda package: (package["name"], package["version"]))


def license_texts(package):
    folder = Path(package["manifest_path"]).parent
    folders = [folder]
    if package["source"].startswith("git+"):
        # A package inside a larger repository, whose licence is at the top.
        top = next(parent for parent in [folder, *folder.parents] if (parent / ".git").exists())
        folders.append(top)
    for folder in folders:
        files = sorted(file for file in folder.iterdir() if file.is_file() and LICENSE_FILE.match(file.name))
        if files:
            return [file.read_text("utf-8", "replace").replace("\r\n", "\n").strip() for file in files]
    return []


def texts_of_same_repository(package, packages, own_texts):
    neighbours = [other for other in packages if other["repository"] == package["repository"] is not None]
    return sorted({text for other in neighbours for text in own_texts[other["id"]]})


def standard_library_notices():
    toolchain = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    page = Path(toolchain, "share/doc/rust/COPYRIGHT-library.html").read_text("utf-8")
    body = page[page.index("</ul>") :]
    text = html.unescape(re.sub(r"<[^>]+>", "", body))
    return re.sub(r"\n\s*\n\s*", "\n\n", text)


def print_notice(subject, text):
    print(f"\n{RULE}\n{subject}\n{RULE}\n\n{text.strip()}")


if __name__ == "__main__":
    main()
