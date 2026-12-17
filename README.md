# sunrise-papi

A clean-room, modular PlaceholderAPI-compatible placeholder engine for [Sunrise](https://github.com/sunrise-org/sunrise) servers, built against [`sunrise-plugin-sdk`](https://github.com/darkliro/sunrise-plugin-sdk) **8.1.2**.

This is a clean-room implementation compatible with PlaceholderAPI. It contains zero upstream Java code.

## Features

- Built-in `player` and `server` expansions plus provider-backed `vault`, `essentials` and `tab` expansions.
- Percent (`%identifier_params%`) and bracket (`{identifier_params}`) closures with relational placeholders, nesting budgets and case-insensitive identifiers.
- Host plugin binding (`PapiPlugin`) exposing the shared `PapiService`, a `PlaceholderResolver` service for peer plugins, and `/papi` commands (`list`, `info`, `parse`, `bcparse`, `reload`, `version`, `help`).

## Live snapshots

The placeholder resolver captures live server and online-player snapshots from the SDK `ServerContext` on enable, reload, command execution and player lifecycle events (join/quit/move/teleport/respawn/world/game mode/death/toggle/level changes). Peer plugins resolving `%server_online%`, `%player_name%`, `%player_world%` and related placeholders therefore see current host state rather than blank defaults.

## Configuration persistence

On enable, the plugin reads `<plugin data dir>/config.toml` (`ctx.data_dir()/config.toml`) and writes the effective default configuration when the file does not exist. `/papi reload` reloads the persisted file instead of resetting to defaults, and programmatic mutations through `PapiService::update_config` / `save_config` are written back to disk.

## Build and test

Requires Rust 1.95 and edition 2024. `sunrise-plugin-sdk` is fetched from GitHub at tag `v8.1.2`; no local sibling checkout is required.

```bash
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

## License

PolyForm Shield License 1.0.0, as declared in `Cargo.toml`. This is a source-available license, not an OSI open-source license.
