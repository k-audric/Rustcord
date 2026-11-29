# Architecture

Rustcord is a native desktop protocol client for existing Discord accounts, with no project messaging service or backend. It permits an authentication-only temporary webview, saved login in the OS credential store, and bounded local caches.

## Workspace layout

- `crates/model`: IDs preserved as strings on the wire / `u64` in memory, typed entities, and absent/null/value patches. No GUI, filesystem, or networking.
- `crates/discord-protocol`: Bounded wire decoding and Discord DTOs, independent of rendering.
- `crates/client-core`: Single UI-thread state owner, generation-tagged events, composer/send lifecycle, navigation, and freshness. Network callbacks never mutate it directly.
- `crates/session-cache`: One active 500-message / 4 MiB timeline with bounded patches and tombstones. Inactive history goes to `local-store`; no unbounded RAM cache per channel.
- `crates/discord-api`: Fixed Discord origin, verified TLS, no redirects, cookies only in the bounded `https://discord.com` device store (see [storage policy](storage-policy.md)), direct routing unless an explicitly granted API proxy extension selects a route, four concurrent REST permits, bounded response bodies, and conservative shared service cooldown.
- `crates/discord-gateway`: Independent Tokio task; JSON without compression, Hello/ACK/heartbeats, Identify/Resume, bounded initial login retries, and persistent reconnection with capped backoff after READY. UI queue overload stops the connection instead of silently losing message mutations.
- `crates/discord-voice`: Native DM and guild media engine (voice WebSocket, UDP discovery, RTP transport authentication, DAVE v1 / OpenMLS E2EE, Opus, Sonora AEC3, RNNoise, DeepFilterNet3, and video/screen sharing) shipped in every desktop build.
- `crates/deepfilternet`: DeepFilterNet3 neural noise suppression in Rust with embedded weights.
- `crates/extensions`: WebAssembly (`wasmi`) extension runtime and package validation.
- `crates/diagnostics`: Opt-in bounded diagnostic logger.
- `crates/local-store`: SQLite transactions, global disk ceilings, and account-isolated messages/drafts. A dedicated worker serializes operations away from rendering.
- `crates/platform`: OS credential store, temporary Wry login webview, tray/hotkeys, native file dialogs, and window effects. No system profile/token extraction. Credential operations are serialized by a dedicated worker to order saves before logout deletion.
- `crates/ui`: `egui` panels, viewport virtualization, themes, design tokens, and multiline composition; typed commands only. No network requests or tokens.
- `apps/desktop`: Wiring, cancellation, bounded queues, native login lifecycle, cache hydration, auto-updater, and `eframe` options. `crates/test-support` is explicitly synthetic; `tools/xtask` and `tools/replay-bench` are development tools.

## Queues, typing, threads, and storage

Incoming typing has its own eight-slot lossy inbox, separate from reliable message events. The producer filters the selected channel and limits duplicate/burst wakeups to eight per two seconds. The consumer collects reliable events first, then typing, and applies typing before reliable events so queued messages and access changes retire older indicators. Core state holds eight fixed identity/deadline slots, scoped to fresh readable text history, with no persistence.

Loaded threads reuse channel models, selection, and history. READY and thread dispatches supply validated guild/parent metadata; the core reconciles scoped active snapshots atomically before removing missing active threads. Removed selected conversations cancel pending history/search and invalidate visible/cache state while preserving drafts. The sidebar builds a bounded two-level parent/thread index with root fallback for malformed parents. Explicit archive browsing shares search/pins' single replaceable read worker and admits at most one transient navigation entry on Open. Sidebar forum discovery shares the existing active-post loader for the displayed guild, with one page in flight and at most 200 posts per forum.

The storage worker admits at most 16 operations within a 16 MiB estimated allocation budget; history payloads retain the active 4 MiB window limit. Its 16-result queue has a separate 16 MiB budget, including results being processed by the UI. Authenticated REST has four permits and a shared cooldown; the cooldown mutex protects admission state rather than the lifetime of a slow response. Gateway control runs independently, and newer navigation cancels old history work. One separate profile task is cancelled by a replacement profile request, closing the card, or connection teardown, and profile responses match the session generation and selected user/guild/request before entering the single 64 KiB RAM view. A separate 16-slot serial message-write worker keeps slow REST writes from blocking call controls. Sends are single-attempt and ambiguous outcomes are never replayed. Credential queues hold four small operations and serialize read/save/delete.

Incremental history saves borrow their loaded channel rows and changed messages rather than cloning the window, and reuse a prepared write statement. Transactional eviction uses occupied SQLite pages as a cheap lower-pressure check, then sums stored payload bytes when occupied pages exceed the history budget. Signed uploads reuse a separate credential-free HTTP client with bounded timeouts and a single-attempt policy; REST bodies reserve bounded capacity from a validated `Content-Length`.

## Rendering, media, and search

The native message renderer uses `pulldown-cmark` without its HTML or command-line features. Parsing is capped at 8,192 UTF-8 bytes / 128 lines, 512 parser events, and 16 nesting levels; complexity overflow falls back to bounded literal text. A 512-entry / 1 MiB estimated source-and-span MRU serves visible messages. HTML remains inert text and Markdown images are placeholders. Named links to exact public Discord emoji/sticker artwork routes render through the bounded media worker and remain editable links in the composer. HTTP(S) links require explicit destination confirmation; nothing fetches them for previews. Up to 32 inline spoiler regions use a fixed reveal mask; concealed spans never enter text selection, accessibility labels, link/reference actions, or emoji rendering.

Bundled OFL Noto CJK/Arabic fallbacks ship without runtime downloads, and `eframe` separately enumerates installed system fonts on a background thread for missing glyphs, including native color emoji.

The active People pane retains at most 100 service list positions and 128 KiB of member metadata. DM participants are retained with navigation; guild member subscriptions are on demand and remain unofficial/live-unverified.

A credential-free media worker constructs Discord CDN image URLs from validated IDs/hashes and validates service-proxied message image URLs, disables redirects and proxy discovery, and runs disk I/O and bounded decoding away from the render thread. Avatars, emoji, and message media use separate bounded working sets. Blocking image decoders share eight process-wide admission slots, decoded results share a 128-item / 128 MiB allocation budget, and account cache directories retain up to 1 GiB / 4,096 encoded images (see [storage policy](storage-policy.md)). Explicit downloads use a separate credential-free client and native save dialogs (`rfd`), bounded at 100 MiB.

Conversation search owns one page of at most 25 ID/author/excerpt records plus bounded mentioned-user metadata, capped at 256 KiB. Queries are capped at 256 characters / 1,024 UTF-8 bytes, HTTP bodies at 512 KiB, and numbered page offsets at 9,975.

Application components reuse bounded model/protocol records and the serial REST write worker. Core state authorizes explicit component selections, validates modal inputs against the received schema, correlates nonce-tagged outcomes, and retires stale/session-changed forms. Profile private-note reads use one independent cancellable task and never reserve the account-write slot.

## Native DM and server voice

`client-core::voice` owns one active call and one incoming indicator, with generation/request matching and no automatic answer. After joined media drops, the desktop rejoins the same channel up to three times (1, 3, and 10 seconds apart) with a fresh voice session. Each rejoin first has the main Gateway confirm its socket with a heartbeat, and a Gateway outage pauses the rejoin without spending an attempt; a kick/move close (4014), lost permission, or a spent budget fails the call and leaves the channel. Existing kind-1 DMs with one recipient, kind-3 group DMs with fewer than 64 recipients, and guild voice channels are eligible. `discord-protocol` decodes `CALL_*` and voice state/server dispatches; `discord-gateway` sends the unofficial normal-user opcodes 13/4.

The desktop consumes redacted, zeroizing voice credentials before core reduction and pairs the owner's session with a channel-scoped voice server/token, bounded by a 30-second allocation deadline. Slow REST cannot block native mute or hangup; call control and notice queues each hold eight items.

`discord-voice` owns the voice WebSocket, public-address UDP discovery, RTP transport authentication, DAVE/OpenMLS state, Opus, and native CPAL audio. TLS/origin validation and required DAVE readiness gate media with no encryption downgrade. Audio callbacks use preallocated rings, while codecs, networking, and device work run off the render thread. Device choices, mute/deafen, and focused `V` push-to-talk remain session-local. See [the voice adapter README](../crates/discord-voice/README.md) and [voice notes](voice.md) for media limits and procedures.

## Known limits

- One RAM channel window (`session-cache`), with inactive history persisted in bounded SQLite storage.
- A CommonMark subset rather than full Discord Markdown parity.
- Conservative shared REST rate cooldown and six initial connection attempts (established sessions keep retrying outages with capped backoff).
- Normal-account gateway, voice, and interaction behavior remains unofficial; see [Discord compatibility](discord-compatibility.md).
