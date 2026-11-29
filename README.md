<p align="center">
  <img src="assets/brand/rustcord.svg" alt="Rustcord" width="96" />
</p>

<h1 align="center">Rustcord</h1>

<p align="center">
  <strong>A lightweight, native Discord desktop client written in Rust, powered by egui and wgpu.</strong>
</p>

<p align="center">
  <a href="#downloads--installation"><strong>Downloads</strong></a> &nbsp;•&nbsp;
  <a href="#highlights"><strong>Highlights</strong></a> &nbsp;•&nbsp;
  <a href="#quick-start"><strong>Quick Start</strong></a> &nbsp;•&nbsp;
  <a href="#feature-matrix"><strong>Features</strong></a> &nbsp;•&nbsp;
  <a href="#architecture-overview"><strong>Architecture</strong></a> &nbsp;•&nbsp;
  <a href="#contributing"><strong>Contributing</strong></a>
</p>

<p align="center">
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/rust-1.99.1_pinned-blue.svg?logo=rust" alt="Rust 1.99.1 Pinned" /></a>
  <a href="crates/ui"><img src="https://img.shields.io/badge/ui-egui%20%2F%20wgpu-orange.svg" alt="UI egui/wgpu" /></a>
  <a href="docs/platform-support.md"><img src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux-informational.svg" alt="Platform Support" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green.svg" alt="License: MIT" /></a>
</p>

---

> [!WARNING]
> **Unofficial and not endorsed by Discord.**
> Rustcord communicates directly with Discord's public gateway and REST endpoints for your existing account. Automating normal accounts outside the official OAuth2/bot API violates Discord's Terms of Service and carries risk of account termination. Technical interoperability does not imply platform approval. Review the [compatibility matrix](docs/discord-compatibility.md) and [authentication guide](docs/authentication.md) before use.

---

## Downloads & Installation

Prebuilt releases target **Windows** and native **Linux** distributions via GitHub [Releases](https://github.com/k-audric/Rustcord/releases) (**macOS** builds are coming soon).

| Platform | Format | Architecture | Details |
|---|---|---|---|
| **Windows** | `-Windows-X64-Setup.exe`, `-Windows-X64.zip` | `x86_64` | Per-user NSIS installer or standalone portable archive ([Windows packaging](packaging/windows/README.md)) |
| **Linux** | `.deb`, `.rpm`, `.pkg.tar.zst` | `x86_64` | Native Ubuntu 26.04, Fedora 43, openSUSE Tumbleweed, and Arch packages ([Linux packaging](packaging/linux/README.md)) |
| **macOS** | Coming soon | — | Planned for a future release ([Platform support](docs/platform-support.md)) |

### Release Channels & Updates

- **Stable & Nightly channels:** Release builds default to **Stable** (`vX.Y.Z`). You can switch to **Nightly** prereleases (published automatically when new commits land on `main`) in **Settings → Updates**.
- **Windows:** Checks GitHub Releases in-app, downloads the release archive verified against `SHA256SUMS.txt`, and installs on restart.
- **Linux:** Checks GitHub Releases in-app, shows release notes when a newer build is available, and links to GitHub Releases for the updated native package.

<details>
<summary><h3>Windows (Installer & Portable)</h3></summary>

1. **NSIS Installer (per-user)**: Run `rustcord-v<version>-Windows-X64-Setup.exe` from GitHub Releases (or `dist-installer\rustcord-<version>-setup.exe` from a local `cargo xtask package` build). It installs to `%LOCALAPPDATA%\Programs\Rustcord` without elevation, creates a Start Menu shortcut with Rustcord's AppUserModelID (`dev.kaudric.rustcord`) for native toast notifications, and registers in Windows Installed Apps.
2. **Portable Archive**: Extract `rustcord-v<version>-Windows-X64.zip` anywhere and launch `rustcord.exe`, or run `powershell -ExecutionPolicy Bypass -File .\setup.ps1` (`-Uninstall` to remove) or `install-notifications.ps1` from the extracted folder beside `rustcord.exe`.

</details>

<details>
<summary><h3>Linux Native Packages</h3></summary>

Download the matching package from GitHub Releases (or build natively on the target distribution with `cargo xtask package --format <deb|rpm|arch|dir>`) and install it:

```sh
sudo apt install ./rustcord-*.deb            # Debian / Ubuntu
sudo dnf install ./rustcord-*.rpm            # Fedora
sudo zypper install ./rustcord-*.rpm         # openSUSE Tumbleweed
sudo pacman -U ./rustcord-*.pkg.tar.zst      # Arch Linux
```

</details>

<details>
<summary><h3>macOS (Coming soon)</h3></summary>

Prebuilt macOS releases are coming soon. Platform scaffolding remains in-tree under `packaging/macos/`.

</details>

---

## Highlights

- **Pure Native Performance:** Built in Rust with `egui` and `wgpu` for low idle CPU usage, bounded memory consumption, and fast startup with no Electron or Node.js runtime.
- **Direct Gateway & REST Transports:** Connects directly to Discord's Gateway and REST endpoints with rate-limit handling, heartbeats, resume/reconnect recovery, and bounded partial payload patching.
- **Secure OS Credential Storage:** Session tokens use the operating system's credential store by default (Windows Credential Manager or Linux Secret Service), with an explicit plaintext fallback option when no keyring is available.
- **Ephemeral Authentication Webview:** Supports native sign-in or Discord's hosted login page inside a temporary platform webview (WebView2 on Windows, WebKitGTK 6 on Linux) with an origin-checked handoff.
- **Bounded Local Persistence:** Recent channel history, drafts, image previews, settings, and diagnostics live in account-isolated, byte- and item-bounded SQLite storage that clears on explicit logout.
- **Voice Calls, Video & Screen Sharing:** Built-in voice engine with DM/group/server calls, Opus, DAVE v1 E2EE, Sonora AEC3 echo cancellation, RNNoise / DeepFilterNet3 noise suppression, push-to-talk, native screen sharing, and hardware-accelerated incoming video decoding.
- **Forum Channels & Active Threads:** Browse forum posts, read active threads with unread markers, and create new forum posts.
- **Server Administration:** Manage server profiles, custom stickers, roles and permissions, audit logs, invites, integrations/webhooks, and member moderation.
- **GIF, Twemoji & Sticker Pickers:** Bundled Twemoji artwork, custom guild emoji search, sticker packs, and KLIPY GIF search with favorites.
- **Built-in Release Updater:** Credential-free Stable & Nightly release checking with SHA-256 verification and in-app restart installation on Windows.
- **Rich Presence & Game Detection:** Local Discord IPC/RPC endpoints and running-game detection with opt-in system tray integration.
- **Extensions & Themes (Coming soon):** WebAssembly (Wasmi) extension runtime and declarative theme infrastructure are present in-tree; Settings UI pages are currently marked **Coming soon**.

---

## Quick Start

### Prerequisites

Rust **1.99.1** is pinned (`rust-toolchain.toml`). Ensure a C/C++ toolchain, CMake, Git, and `libclang` are installed for your platform (the voice engine and bundled TLS libraries build from source):

- **Windows:** Visual Studio C++ Build Tools and WebView2 Runtime (plus NSIS `makensis` if building the Setup installer).
- **Linux:** GCC/Clang, CMake, `pkg-config`, ALSA & PulseAudio dev headers, GTK 4, WebKitGTK 6.0, GStreamer dev packages, fontconfig, and Vulkan drivers (or run `sudo bash packaging/linux/install-build-deps.sh`; see [Platform Support](docs/platform-support.md)).

### Running Locally

```sh
# 1. Run with offline synthetic demo data (no account or network traffic)
cargo run --locked --features demo -- --demo

# 2. Launch the standard client (uses saved login or sign-in screen)
cargo run --locked
```

Default source builds keep SQLite, image caches, extensions, and game metadata in `rustcord-development` inside the OS local data directory, isolated from installed Rustcord data (`rustcord`). Set `RUSTCORD_DATA_DIR` to an absolute path when separate data roots are needed.

Demo fixtures and simulated actions are excluded from normal app and package builds. Build with `--features demo` and launch with `--demo` to enable them; `--demo-*` scenario flags additionally require `--demo`. `cargo xtask package` always builds without demo support.

### Workspace Commands

```sh
# Run full workspace validation (formatting, Clippy, tests, policy checks)
cargo xtask check

# Run release reducer benchmark
cargo replay

# Run authentication bridge JS test harness
node tests/login-handoff.cjs

# Package release build (Windows portable + NSIS installer, or Linux native packages)
cargo xtask package
```

---

## Feature Matrix

| Capability | Status | Notes |
|---|---|---|
| **Navigation & Guilds** | Implemented | Collapsible categories, cached icons, guild/forum channels, threads, DMs, People pane, context menus |
| **Message Timeline** | Implemented | Virtualized rows, link confirmations, spoilers, embed cards/galleries, unread banners, local timestamps |
| **Markdown & System Messages** | Implemented | Formatting, code blocks, blockquotes, links, clickable member names |
| **Reactions & Emojis** | Implemented | Bundled Twemoji atlas + vectors, quick reactions, emoji picker, custom guild emojis |
| **GIFs & Media Search** | Implemented | KLIPY GIF picker with search and favorites |
| **User Mentions & Autocomplete** | Implemented | Mention highlights and composer autocomplete |
| **Media Previews & Video Player** | Implemented | Inline video playback where platform codecs are available, save/copy menus, image viewer |
| **File & Attachment Uploads** | Implemented | Multi-file staging, thumbnails, progress tracking, drag-and-drop |
| **Voice Engine & Calls** | Implemented | DM/group/server calls, Opus, DAVE v1 E2EE, Sonora AEC3, RNNoise, DeepFilterNet3, push-to-talk (`V`) |
| **Voice Messages** | Implemented | Inline waveform playback with bounded streaming buffering |
| **Screen Sharing & Video** | Implemented | Native screen capture (Windows Graphics Capture, Linux portal/PipeWire) and camera send |
| **Stream & Camera Viewing** | Implemented | Hardware-accelerated decoding (DirectX, VA-API) where available |
| **Threads & Forum Channels** | Implemented | Forum post list, active threads, and thread/post creation |
| **Server Administration** | Implemented | Profiles, custom stickers, roles/permissions, audit log filters, invites, webhooks, moderation |
| **Auto-Updater (Stable & Nightly)** | Implemented | GitHub Releases checking, SHA-256 verified Windows self-update, Linux update alerts |
| **Extensions & Themes** | Coming soon | Wasm extension SDK and theme runtime present in-tree; Settings UI marked Coming soon |
| **Keybinds & Shortcuts** | Implemented | Keybind sheet, global voice hotkeys, quick edit (`Up`), quick delete (`Backspace`) |
| **Rich Presence & Game IPC** | Implemented | Discord IPC/WebSocket RPC servers, process detection, system tray |
| **Profile Cards & Editing** | Implemented | Profile popouts, badges/connections, live profile & accent preview editor |
| **Persistence & Drafts** | Implemented | Bounded SQLite cache, OS credential store, clean logout erasure |
| **Internationalization** | Partial | Bundled Inter, CJK, Arabic, Math, and Symbols 2 fonts; 15 Fluent UI locales |

---

## Architecture Overview

Rustcord is structured as a multi-crate Cargo workspace separating UI rendering from protocol models, transports, media, and persistence:

```text
rustcord/
├── apps/
│   └── desktop/          # Application entrypoint, CLI flags, updater, window lifecycle
├── crates/
│   ├── client-core/      # Client state coordinator, generation tracking, events
│   ├── session-cache/    # In-memory bounded cache and state reconciliation
│   ├── ui/               # egui widgets, message virtualizer, themes, design tokens
│   ├── model/            # Strongly-typed Discord domain entities
│   ├── discord-protocol/ # Wire protocol serialization and partial payload patches
│   ├── discord-api/      # HTTP/2 REST client with rate limiting and backoff
│   ├── discord-gateway/  # WebSocket gateway client with heartbeat and resume
│   ├── discord-voice/    # Opus codecs, RTP/UDP transport, DAVE v1, AEC, noise suppression, video
│   ├── deepfilternet/    # DeepFilterNet3 noise suppression in Rust with embedded weights
│   ├── extensions/       # Wasm extension runtime and package validation
│   ├── diagnostics/      # Opt-in bounded diagnostic logger
│   ├── local-store/      # Bounded SQLite database for history, drafts, settings
│   ├── platform/         # OS credential store, tray, hotkeys, webviews, window effects
│   └── test-support/     # Deterministic synthetic fixtures and mocks
├── extensions/           # SDK crate, packager, and extension catalog manifest
└── tools/
    ├── replay-bench/     # Benchmarking harness for state reducers
    └── xtask/            # Workspace automation tasks (packaging, checks, linting)
```

---

## Security & Storage Policy

- **Token Protection:** Tokens use the native OS credential store by default. An explicit Storage setting permits private, bounded plaintext files only when no OS credential store exists; active secrets remain redacted in memory.
- **Local Cache Bounds:** SQLite stores recent channel history, drafts, settings, diagnostics, and preview metadata under strict byte and count bounds (not encrypted at rest).
- **Clean Logout:** Explicit logout stops active network sessions, purges in-memory secrets, deletes stored credentials, and clears that account's local cache and drafts.
- **Zero Telemetry:** Rustcord contains no analytics, telemetry, crash collectors, or tracking beacons.
- **Platform Integrity:** No CAPTCHA/MFA bypasses, bot substitutions, token scrapers, or backend relays.

For full details, review the [Storage Policy](docs/storage-policy.md), [Threat Model](docs/threat-model.md), and [Security Policy](SECURITY.md).

---

## Documentation

- [Architecture & Monorepo Design](docs/architecture.md)
- [Discord Compatibility & Protocol Details](docs/discord-compatibility.md)
- [Authentication & Login Handoff](docs/authentication.md)
- [Storage Policy & Cache Retention](docs/storage-policy.md)
- [Platform Support & Build Requirements](docs/platform-support.md)
- [Voice Architecture & Procedure](docs/voice.md)
- [Design Tokens & UI Styling](docs/design.md)
- [Threat Model & Security](docs/threat-model.md)
- [Third-Party Licenses & Notices](THIRD_PARTY_NOTICES.md)

<details>
<summary>Extension SDK & Theme API Preview Documentation</summary>

- [Extensions & Plugin Architecture](docs/extensions.md)
- [Extension SDK Overview](docs/extension-sdk-overview.md)
- [Extension SDK Reference](docs/extension-sdk-reference.md)
- [Extension SDK Actions](docs/extension-sdk-actions.md)
- [Extension SDK Troubleshooting](docs/extension-sdk-troubleshooting.md)
- [SDK Examples & Authoring Guide](examples/extensions/README.md)
- [Theme API Specification](docs/theme-api.md)

</details>

---

## Contributing

Contributions, bug reports, and feature ideas are welcome:

- **Bug Reports:** [Open a bug report](https://github.com/k-audric/Rustcord/issues/new?template=bug_report.yml) (use **Settings → Updates → Copy issue diagnostics** for quick version and OS details).
- **Feature Requests:** [Suggest a feature or enhancement](https://github.com/k-audric/Rustcord/issues/new?template=feature_request.yml).
- **Pull Requests:** Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a PR so changes follow the workspace checks and storage/protocol boundaries.
- **Conduct & Security:** Participation is governed by our [Code of Conduct](CODE_OF_CONDUCT.md); report security vulnerabilities privately via [SECURITY.md](SECURITY.md).

---

## License

Rustcord is licensed under the **MIT License** ([LICENSE](LICENSE)).

Third-party library notices, bundled font licenses, and Twemoji graphics licenses are cataloged in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
