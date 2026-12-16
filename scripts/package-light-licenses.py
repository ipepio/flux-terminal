#!/usr/bin/env python3
"""Populate light-variant license inventory and third-party notices."""

import json
import re
import shutil
import stat
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PREFIXES = (
    "LICENSE",
    "LICENCE",
    "COPYING",
    "NOTICE",
    "COPYRIGHT",
    "UNLICENSE",
)
OVERRIDES = {
    ("harfrust", "0.5.2"): ROOT / "packaging/licenses/harfrust-0.5.2/LICENSE",
}
TREE_LINE = re.compile(r"^(\S+) v(\S+)(?: \(.+\))?$")


class Failure(Exception):
    pass


def run(args):
    result = subprocess.run(args, cwd=ROOT, capture_output=True, text=True)
    if result.returncode:
        raise Failure(
            f"{' '.join(args)} failed: "
            f"{result.stderr.strip() or result.stdout.strip()}"
        )
    return result.stdout


def is_license_name(name):
    upper = name.upper()
    return any(
        upper == prefix or upper.startswith(prefix + separator)
        for prefix in PREFIXES
        for separator in "-._"
    )


def is_regular(path):
    return stat.S_ISREG(path.lstat().st_mode)


def license_files(pkg_dir):
    return sorted(
        entry.name
        for entry in Path(pkg_dir).iterdir()
        if is_license_name(entry.name) and is_regular(entry)
    )


def copy_new(src, dst):
    with src.open("rb") as source, dst.open("xb") as target:
        shutil.copyfileobj(source, target)
    dst.chmod(0o644)


def make_dir(path, exist_ok=False):
    path.mkdir(mode=0o755, exist_ok=exist_ok)
    path.chmod(0o755)


def main():
    if len(sys.argv) != 2:
        raise Failure(f"usage: {sys.argv[0]} PACKAGE_DIR")
    pkg = Path(sys.argv[1]).resolve()
    if not pkg.is_dir():
        raise Failure(f"package directory does not exist: {pkg}")

    host = next(
        (
            entry.split()[1]
            for entry in run(["rustc", "-vV"]).splitlines()
            if entry.startswith("host: ")
        ),
        None,
    )
    if not host:
        raise Failure("cannot determine rustc host")
    metadata = json.loads(run([
        "cargo", "metadata", "--locked", "--offline",
        "--format-version", "1", "--filter-platform", host,
    ]))
    pkgs = metadata["packages"]
    packages = {(p["name"], p["version"]): p for p in pkgs}
    if len(packages) != len(pkgs) or len({p["id"] for p in pkgs}) != len(pkgs):
        raise Failure("duplicate package metadata or cargo id")

    graph = set()
    for line in run([
        "cargo", "tree", "--locked", "--offline", "-p", "flux-app-light",
        "--edges", "normal", "--prefix", "none", "--no-dedupe",
        "--color", "never", "--target", host,
    ]).splitlines():
        match = TREE_LINE.fullmatch(line)
        if not match:
            raise Failure(f"unexpected cargo tree line: {line!r}")
        graph.add((match.group(1), match.group(2)))
    if not graph:
        raise Failure("cargo tree returned no packages")
    names = {name for name, _ in graph}
    if "flux-app-light" not in names:
        raise Failure("cargo tree graph does not contain flux-app-light")
    if "flux-agent" in names:
        raise Failure("cargo tree graph contains forbidden flux-agent")

    licenses = pkg / "licenses"
    make_dir(licenses, exist_ok=True)
    own_ids = set(metadata["workspace_members"])
    inventory, missing = [], []
    for key in sorted(graph):
        name, version = key
        info = packages.get(key)
        if info is None:
            raise Failure(f"package missing from metadata: {name} {version}")
        inventory.append(
            f"{name}\t{version}\t{info.get('license') or 'UNDECLARED'}\n"
        )
        if info["id"] in own_ids:
            continue
        if key in OVERRIDES:
            source = OVERRIDES[key]
            if not is_regular(source):
                raise Failure(
                    f"license source is not a regular file: {source}"
                )
            copies = [(source, source.name)]
        else:
            pkg_dir = Path(info["manifest_path"]).parent
            copies = [
                (pkg_dir / filename, filename)
                for filename in license_files(pkg_dir)
            ]
        if not copies:
            missing.append(f"{name} {version}")
            continue
        dest = licenses / f"{name}-{version}"
        make_dir(dest)
        for source, filename in copies:
            copy_new(source, dest / filename)
    if missing:
        raise Failure("missing license files for: " + ", ".join(missing))
    copyright = (
        Path(run(["rustc", "--print", "sysroot"]).strip())
        / "share/doc/rust/COPYRIGHT-library.html"
    )
    try:
        regular = is_regular(copyright)
    except FileNotFoundError:
        print(
            f"warning: rust copyright not available: {copyright}",
            file=sys.stderr,
        )
    else:
        if not regular:
            raise Failure(f"rust copyright is not a regular file: {copyright}")
        dest = licenses / "rust-std"
        make_dir(dest)
        copy_new(copyright, dest / "COPYRIGHT-library.html")

    out = pkg / "cargo-license-inventory.tsv"
    with out.open("x", encoding="utf-8", newline="\n") as output:
        output.writelines(inventory)
    out.chmod(0o644)


if __name__ == "__main__":
    try:
        main()
    except (
        Failure,
        OSError,
        ValueError,
        subprocess.SubprocessError,
    ) as exc:
        print(f"error: {exc}", file=sys.stderr)
        raise SystemExit(1)
