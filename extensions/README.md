# Rustcord Extensions Workspace

This directory contains the Rustcord extension SDK, packager tool, and shared catalog manifest:

| Path | Purpose |
| --- | --- |
| `sdk/` | Rust crate (`rustcord-extension-sdk`) defining the Wasm extension ABI |
| `pack.py` | Packager combining a `manifest.json` and `.wasm` binary into a `.rustcord-extension` package |
| `catalog.json` | Empty runtime extension catalog (`{"api_version": 1, "entries": []}`) |
| `Cargo.toml` | Standalone Wasm workspace for the extension SDK |

Settings > Extensions and Settings > Themes are currently marked **Coming soon** in the client UI,
and no third-party plugins or themes are bundled in Rustcord builds.

To explore writing an extension against the SDK, see [examples/extensions/README.md](../examples/extensions/README.md)
and [docs/extensions.md](../docs/extensions.md).
