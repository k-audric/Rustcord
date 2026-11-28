# Contributing to Rustcord

Build and check changes with the pinned Rust toolchain (`rust-toolchain.toml`) and committed `Cargo.lock`:

```sh
cargo xtask check
node tests/login-handoff.cjs
node tests/license-policy.cjs
```

## Guidelines

- Keep UI, model, protocol, storage, and transport boundaries clear.
- Bound item counts and byte sizes on queues, caches, and wire parsers; return explicit errors instead of panicking on malformed input.
- Preserve unrelated work and keep platform/protocol claims accurate, noting synthetic versus live verification.
- Never request, store unnecessarily, or log Discord authentication tokens or private user data.
- Update relevant documentation under `docs/` when changing protocol, storage, platform, or dependency behavior.
- All original contributions are licensed under the **MIT License** ([LICENSE](LICENSE)).

See [docs/architecture.md](docs/architecture.md), [docs/design.md](docs/design.md), [docs/discord-compatibility.md](docs/discord-compatibility.md), [docs/storage-policy.md](docs/storage-policy.md), and [docs/platform-support.md](docs/platform-support.md) for architecture and boundary details.
