# Архитектура — ai-mines-rs

> Целевая топология слоёв и зависимостей. Источник требований: `SYSTEM.md`
> (§2, §13, §14, §16), `AGENTS.md` (§17). Фактические `[dependencies]` в
> crate'ах пока пусты (T0.1 — skeleton); разводка зависимостей выполняется
> в Phase 1–9. Диаграмма ниже описывает целевое состояние.

## Слои

Снизу вверх:

| Слой | Crate | Назначение | Зависит от |
|------|-------|-----------|-----------|
| 0 — общие типы | `mining_shared` | `ids`, `errors`, `types` | ни от чего |
| 1 — доменная логика | `mining_engine` | генерация, клетки, работники, склад, заказы, смены, tick | `mining_shared` |
| 2 — персистентность | `mining_persistence_sqlite` | миграции, репозитории, сборка/сохранение `EngineState` | `mining_engine` (+ `mining_shared` транзитивно) |
| 2 — представление | `mining_bevy_app` | render, input, UI, application layer | `mining_engine` (+ `mining_shared` транзитивно) |

`mining_shared` → `mining_engine` → { `mining_persistence_sqlite`,
`mining_bevy_app` }.

Структура crate'ов (целевая, `SYSTEM.md` §16.2):

- `mining_shared/` — `src/ids.rs`, `errors.rs`, `types.rs`
- `mining_engine/` — `src/lib.rs`, `commands/`, `queries/`, `state/`,
  `simulation/`, `generation/`, `economy/`, `workers/`, `orders/`,
  `storage/`, `time/`
- `mining_persistence_sqlite/` — `src/lib.rs`, `migrations/`, `repositories/`
- `mining_bevy_app/` — `src/main.rs`, `plugins/`, `rendering/`, `input/`,
  `ui/`, `application/`

## Диаграмма зависимостей

```
   mining_bevy_app ──── autosave (application layer) ────▶ mining_persistence_sqlite
   (render/input/UI)                                        (SQLite adapter)
        │                                                        │
        │ depends on                                             │ depends on
        ▼                                                        ▼
                     mining_engine
                     (доменная логика,
                      авторитетное состояние)
                           │
                           │ depends on
                           ▼
                     mining_shared
                     (ids / errors / types)
```

Разрешённые рёбра (однонаправленные):

- `mining_bevy_app` → `mining_engine`
- `mining_persistence_sqlite` → `mining_engine`
- `mining_engine` → `mining_shared`
- `mining_bevy_app` → `mining_persistence_sqlite` — только для оркестрации
  autosave по событию `autosave_requested` (application layer внутри
  `mining_bevy_app/src/application/` вызывает persistence adapter; см. поток
  autosave ниже). Не используется для прямого доступа к игровому состоянию.

Запрещённые рёбра (`✕`):

- `✕` `mining_engine` → `bevy` / render / input типы
- `✕` `mining_engine` → SQLite-драйвер (`rusqlite` и т.п.)
- `✕` `mining_bevy_app` читает/пишет игровое состояние через SQLite в обход
  `engine.apply` / `engine.read` (доступ к игровому состоянию — только через
  engine; SQLite используется лишь для autosave, оркестрируемого application
  layer через persistence adapter)
- `✕` обратные рёбра: `mining_shared` ни от кого не зависит

## Правило: engine не зависит от Bevy / SQLite / render

`mining_engine` — чистая Rust-библиотека. Она **не импортирует** `bevy`,
rendering-типы, window/input API, SQLite-драйвер (`SYSTEM.md` §16.3). Engine
зависит только от `mining_shared`.

Авторитетное состояние игры всегда находится в `mining_engine`. В Bevy ECS
хранится **только визуальное представление**: entity клетки/работника,
mesh/material/transform, selected/hover, camera (`SYSTEM.md` §16.4). Bevy
не содержит игровой логики добычи, склада, заказов, генерации и смен.

Engine не пишет в SQLite сам (`SYSTEM.md` §14): в конце смены он возвращает
событие `autosave_requested`, которое обрабатывает application layer (см. ниже).

## Правило: bevy_app взаимодействует с engine только через apply / read

Весь доступ UI/render-слоя к игре — через публичный контракт engine
(`SYSTEM.md` §16.3, `AGENTS.md`):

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

`mining_bevy_app` меняет состояние только через `engine.apply(command)` и
читает только через `engine.read(query)`. Прямой доступ к полям `EngineState`
из bevy_app запрещён (`SYSTEM.md` §2, правило §17.2; `AGENTS.md` правило 2).
Обходные пути (мутация состояния минуя engine) запрещены.

## Поток данных: apply / read

```
  input (клик/клавиша) ──▶ bevy_app ──apply(command)──▶ mining_engine
                              ◀──read(query)──            │
                              │                            ▼
                          обновление                  mutate EngineState
                          Bevy ECS (визуал)            (авторитетное)
                              ▲                            │
                              └────── read(query) ◀─────────┘
```

Bevy-системы на каждом кадре: применить накопленные команды через `apply`,
затем синхронизировать визуальные entity по результатам `read`.

## Поток данных: autosave

Engine сам не обращается к SQLite. Сохранение оркестрируется событием
(`SYSTEM.md` §14, §16.4):

```
  mining_engine: смена завершена
        │
        │  ApplyResult.events = [{ autosave_requested, reason: shift_completed }]
        ▼
  mining_bevy_app / application/  ──save(state)──▶  mining_persistence_sqlite
        │                                                │
        │  (получает EngineState через engine.export_state())  │
        ▼                                                ▼
  готов к следующей смене                         SQLite (структурно)
```

Persistence adapter (`mining_persistence_sqlite`) — отдельный crate
(`SYSTEM.md` §16.5). Отвечает за:

- миграции схемы;
- чтение таблиц → сборка `EngineState`;
- `GameEngineImpl::from_state(state)` — восстановление engine;
- сохранение `EngineState` в SQLite.

Хранение структурное, не одним JSON-blob (`SYSTEM.md` §13). Таблицы: `saves`,
`levels`, `chunks`, `cells`, `cell_components`, `workers`, `storages`,
`orders`, `order_requirements`.

Восстановление игры: adapter читает SQLite → собирает `EngineState` →
`GameEngineImpl::from_state(state)`. Engine ничего не знает про SQLite.