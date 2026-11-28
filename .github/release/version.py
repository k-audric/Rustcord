"""Update workspace package versions in place while preserving lockfiles and formatting."""

import glob
import pathlib
import re
import sys
import tomllib

VERSION_RE = re.compile(
    r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-nightly\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))?$"
)


def read_exact(path: pathlib.Path) -> str:
    return path.read_bytes().decode("utf-8")


def write_preserving_eol(path: pathlib.Path, content: str) -> None:
    path.write_bytes(content.encode("utf-8"))


def update(version: str) -> None:
    if not VERSION_RE.fullmatch(version):
        raise ValueError(f"Expected a stable or nightly semantic version, got {version!r}")

    manifest = pathlib.Path("Cargo.toml")
    source = read_exact(manifest)
    workspace = tomllib.loads(source)["workspace"]
    previous = workspace["package"]["version"]
    if previous == version:
        return

    names: set[str] = set()
    for pattern in workspace["members"]:
        for path in glob.glob(f"{pattern}/Cargo.toml"):
            package = tomllib.loads(read_exact(pathlib.Path(path)))["package"]
            if package.get("version") == {"workspace": True}:
                names.add(package["name"])
    assert "rustcord" in names, "Desktop package must inherit the workspace version"

    updated, count = re.subn(
        r'(\[workspace\.package\]\r?\nversion\s*=\s*")[^"]+("\r?\n)',
        lambda match: match[1] + version + match[2],
        source,
        count=1,
    )
    assert count == 1, "Cannot locate [workspace.package] version in Cargo.toml"
    write_preserving_eol(manifest, updated)

    for path in (pathlib.Path("Cargo.lock"), pathlib.Path("fuzz/Cargo.lock")):
        sections = read_exact(path).split("[[package]]")
        for index in range(1, len(sections)):
            section = sections[index]
            package = tomllib.loads(section)
            if package["name"] in names and "source" not in package:
                assert package["version"] == previous, (
                    f"Unexpected local lockfile version in {path}: {package['version']} != {previous}"
                )
                section = re.sub(
                    r'(?m)^version = "[^"]+"(\r?)$',
                    rf'version = "{version}"\1',
                    section,
                    count=1,
                )
            for name in names:
                section = section.replace(f'"{name} {previous}"', f'"{name} {version}"')
            sections[index] = section
        write_preserving_eol(path, "[[package]]".join(sections))

    plist = pathlib.Path("packaging/macos/Info.plist")
    plist_source, count = re.subn(
        r"(<key>CFBundleShortVersionString</key><string>)[^<]+(</string>)",
        lambda match: match[1] + version.split("-")[0] + match[2],
        read_exact(plist),
    )
    assert count == 1, "Cannot locate CFBundleShortVersionString in packaging/macos/Info.plist"
    write_preserving_eol(plist, plist_source)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: version.py <version>")
    update(sys.argv[1])
