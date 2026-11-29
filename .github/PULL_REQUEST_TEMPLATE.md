## Summary

<!-- Describe what this pull request changes and why. Link related issues below if applicable. -->

Fixes #

## Type of Change

- [ ] Bug fix (non-breaking change addressing an issue)
- [ ] New feature or enhancement
- [ ] UI / UX improvement
- [ ] Performance, refactoring, or tests
- [ ] Documentation or packaging

## Verification

- **Checks run locally:**
  - [ ] `cargo fmt --all -- --check`
  - [ ] `cargo xtask check`
  - [ ] `node tests/login-handoff.cjs` (if authentication changed)
  - [ ] `node tests/license-policy.cjs` (if dependencies changed)
- **Evidence (synthetic fixtures vs. live account):**
  <!-- Describe how you tested the change. Include before/after screenshots for UI changes. Do NOT include tokens, credentials, or private messages. -->

## Checklist

- [ ] Changes stay focused and preserve unrelated work
- [ ] Caches, queues, payloads, and logs remain byte- and item-bounded
- [ ] No Discord tokens, credentials, challenge bypasses, or telemetry added
- [ ] Relevant `docs/` files updated if protocol, storage, platform, or dependency claims changed
- [ ] I confirm my contributions are submitted under the project's [MIT License](LICENSE)
