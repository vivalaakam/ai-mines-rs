# Repository Guidelines

Idle mining game на Rust + Bevy. Источник истины — `SYSTEM.md` §2, §16, §17;
проектная документация (архитектура, engine API, дизайн, persistence) — в `docs/`.
Спецификации: `REQUIREMENTS.md`, `SYSTEM.md`, `TASKS.md`.

## Project Structure & Module Organization

Cargo workspace (`edition = "2024"`, `rust-version = "1.95"`), 5 crate'ов под `crates/`:

- `mining_shared` — общие типы: `ids`, `errors`, `types`. Не зависит ни от чего выше.
- `mining_generator_go` — точный Rust-порт генератора мира `ai-mines-go/lua/generation/*`
  (Park-Miller RNG, 5×5 initial chunk area, obstacle/deposit fill, carve path, lazy chunks).
  Зависит только от `mining_shared`; `mining_engine` использует его для генерации.
  Паритет с референсом закреплён тестами.
- `mining_engine` — чистая Rust-библиотека, вся доменная логика
  (генерация, клетки, работники, склад, заказы, смены, tick-система).
  НЕ импортирует `bevy`, render/input типы, SQLite-драйвер.
- `mining_persistence_sqlite` — миграции и репозитории, сборка/сохранение
  `EngineState`. Engine ничего не знает про SQLite.
- `mining_bevy_app` — render, input, UI. Не содержит игровой логики.

Граф зависимостей (основная цепочка; верхние crate'ы также напрямую зависят от
`mining_shared`/`mining_engine`): `mining_shared` ← `mining_generator_go` ← `mining_engine` ←
`mining_persistence_sqlite` ← `mining_bevy_app`. `bevy` — только в `mining_bevy_app`,
`rusqlite` — только в `mining_persistence_sqlite`, `thiserror` — в `mining_shared`.

Публичный контракт engine:

```rust
pub trait GameEngine {
    fn apply(&mut self, command: EngineCommand) -> ApplyResult;
    fn read(&self, query: EngineQuery) -> ReadResult;
    fn export_state(&self) -> EngineState;
}
impl GameEngineImpl {
    pub fn new(config: NewGameConfig) -> Self;
    pub fn from_state(state: EngineState) -> Self;
}
```

## Architectural Rules (SYSTEM.md §17 — неизменны)

1. Нельзя менять состояние игры вне engine.
2. UI/render работает только через `apply` и `read` — прямого доступа к
   состоянию нет.
3. Engine не зависит от render/UI.
4. Engine не зависит напрямую от SQLite.
5. SQLite доступен только через persistence adapter (`mining_persistence_sqlite`); обход adapter'а (прямое обращение к SQLite из engine/UI) запрещён.
6. Любое изменение, затрагивающее логику, сопровождается тестом.
7. Перед завершением задачи агент обязан запустить lint → format → typecheck/build → tests.
8. Все проверки прошли → commit в текущую ветку.
9. Проверки не прошли → commit запрещён.
10. В описании задачи/коммита явно указать, какие проверки запускались.

## Build, Test, and Development Commands

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
cargo build --all
cargo run -p mining_bevy_app  # запуск игры
```

Один тест: `cargo test -p mining_engine <test_name>`.

## Coding Style & Naming Conventions

`rustfmt.toml`: `max_width = 100`. Clippy обязательно с `-D warnings`
(любое предупреждение ломает сборку). Engine crate хранит только
авторитетное состояние; в Bevy ECS — только визуальное представление
(entity клеток/работников, mesh/material/transform, selected/hover, camera).

## Testing Guidelines

Unit-тесты в каждом crate'е. Обязательные категории (`SYSTEM.md` §16.6):
генератор (property-like, если возможно), достижимость вход→спуск,
lazy chunk generation, flood fill пустот, видимость радиуса 5,
tick и смены, заказы, склады, SQLite adapter. Паритет генератора
с Go+Lua-референсом закреплён интеграционными тестами
`crates/mining_generator_go/tests/generator_parity.rs` и
`crates/mining_engine/tests/parity_run.rs`.

## Commit & Pull Request Guidelines

Конвенция сообщений: `T<фаза>.<номер>: описание` по задачам из `TASKS.md`
(пример: `T2.2: GameEngine trait и типы команд/запросов в mining_engine`).
Следуй §17: коммить только после зелёных `fmt/clippy/test/build`.
В коммите указывай, какие проверки запускались. PR-шаблона нет.
