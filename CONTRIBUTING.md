# Contributing to Rustcord

Thank you for your interest in contributing to Rustcord. Please review the project boundaries below and our [Code of Conduct](CODE_OF_CONDUCT.md) before opening an issue or pull request.

## Reporting Bugs & Suggesting Features

- **Bug Reports:** Open an issue using the [Bug Report form](https://github.com/k-audric/Rustcord/issues/new?template=bug_report.yml). You can copy your client version, OS, and display scale quickly from **Settings → Updates → Copy issue diagnostics**.
- **Feature Requests:** Use the [Feature Request form](https://github.com/k-audric/Rustcord/issues/new?template=feature_request.yml).
- **Security Vulnerabilities:** Do **not** open a public issue. Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).
- **Privacy:** Never attach Discord authentication tokens, session secrets, credentials, or private messages in issues, logs, or screenshots.

## Pull Request Workflow

1. Fork the repository and create a scoped branch from `main`.
2. Keep pull requests focused on a single bug fix, feature, or documentation update, and preserve unrelated work.
3. Follow `rustfmt` (`cargo fmt --all`) and use concise [Conventional Commit](https://www.conventionalcommits.org/) messages (e.g., `fix(ui): ...`, `feat(voice): ...`, `docs: ...`).
4. Verify your changes locally with the pinned Rust toolchain (`rust-toolchain.toml`) and committed `Cargo.lock`:

```sh
cargo xtask check
node tests/login-handoff.cjs
node tests/license-policy.cjs
```

5. Complete the checks and checklist in the pull request template, state whether verification used synthetic fixtures or live testing, and attach before/after screenshots for UI changes.

## Engineering Guidelines

- Keep UI, model, protocol, storage, and transport boundaries clear.
- Bound item counts and byte sizes on queues, caches, and wire parsers; return explicit errors instead of panicking on malformed input.
- Preserve unrelated work and keep platform/protocol claims accurate, noting synthetic versus live verification.
- Never request, store unnecessarily, or log Discord authentication tokens or private user data.
- Update relevant documentation under `docs/` when changing protocol, storage, platform, or dependency behavior.
- All original contributions are licensed under the **MIT License** ([LICENSE](LICENSE)).

See [docs/architecture.md](docs/architecture.md), [docs/design.md](docs/design.md), [docs/discord-compatibility.md](docs/discord-compatibility.md), [docs/storage-policy.md](docs/storage-policy.md), and [docs/platform-support.md](docs/platform-support.md) for architecture and boundary details.
