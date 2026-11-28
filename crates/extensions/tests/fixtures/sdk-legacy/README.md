# Compiled legacy SDK fixture

`app-toolbox.rustcord-extension` is built for Rustcord from the legacy capability/action subset of `examples/extensions/app-toolbox`.
Source and package license: MIT.

- Package bytes: 1139911
- Wasm bytes: 393173
- Package SHA-256: `fd2083c0edea0848bfe8073ed1326fec7f087b105200f77a272b5f80ca45dc58`

This preserves the App Toolbox binary from before message-details/relationships
and later channel-metadata/member-details additions. Its original manifest and
strict event vocabulary remain unchanged. `legacy_sdk_check` runs synthetic
foreground and app-data inputs through the current real Wasm sandbox, then
checks that newer event kinds are rejected by the original manifest before
execution. It does not exercise enable/disable, reload, install or account
lifecycle behavior and does not establish live Discord compatibility.

Run from the repository root:

```sh
cargo run --locked --release -p extensions --example legacy_sdk_check
```
