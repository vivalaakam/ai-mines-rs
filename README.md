# ai-mines-rs

Idle mining game prototype на Rust + Bevy.

## Crates

- `mining_shared` — общие ids, scalar types, resources, errors.
- `mining_engine` — чистая доменная логика без Bevy и SQLite.
- `mining_persistence_sqlite` — SQLite save/load adapter для `EngineState`.
- `mining_bevy_app` — Bevy application layer: render/input/UI/tick/autosave.

## Run

```bash
cargo run -p mining_bevy_app
```

## Checks

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
cargo build --all
```

## Architecture

Game state mutates only through `GameEngine::apply`; reads go through
`GameEngine::read`. Engine exports `EngineState` for persistence, but has no
SQLite or Bevy dependency.
