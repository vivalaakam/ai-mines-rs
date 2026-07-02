# TASKS.md — Idle Mining Game (Rust + Bevy)

> План работ по проекту ai-mines-rs.
> За раз выполняется одна задача. Каждая задача завершается коммитом
> только после прохождения: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`,
> `cargo test --all`, `cargo build --all`.
> Источники требований: SYSTEM.md, REQUIREMENTS.md.

## Легенда статусов

- `[ ]` — не начато
- `[~]` — в работе
- `[x]` — завершено (коммит сделан)
- `[!]` — заблокировано / вопрос

---

## Phase 0 — Scaffolding & Documentation

### T0.1 — Git init, Cargo workspace skeleton, CI commands

- [x] Инициализировать git-репозиторий.
- [x] Создать Cargo workspace с 4 пустыми crate'ами:
  `crates/mining_shared`, `crates/mining_engine`,
  `crates/mining_persistence_sqlite`, `crates/mining_bevy_app`.
- [x] Root `Cargo.toml` с `[workspace] members`, общими профилями,
  `rust-version = "1.95"`, `edition = "2024"`.
- [x] `.gitignore` (target/, *.db, saves/).
- [x] `rustfmt.toml` (100 cols, 4-space indent — но rustfmt использует tab/2-space по умолчанию;
  зафиксировать max_width=100).
- [x] `clippy.toml` если нужно. (опущен — не нужен для пустых crate'ов)
- [x] Проверить: `cargo build --all` проходит на пустых crate'ах.

**Файлы:**
- `Cargo.toml` (workspace root)
- `crates/mining_shared/Cargo.toml`, `src/lib.rs`
- `crates/mining_engine/Cargo.toml`, `src/lib.rs`
- `crates/mining_persistence_sqlite/Cargo.toml`, `src/lib.rs`
- `crates/mining_bevy_app/Cargo.toml`, `src/main.rs`
- `.gitignore`, `rustfmt.toml`

### T0.2 — AGENTS.md (правила для кодовых агентов)

- [x] Зафиксировать все 10 правил из SYSTEM.md §17.
- [x] Обязательные команды проверок.
- [x] Запрет прямого изменения состояния вне engine.
- [x] Запрет обхода persistence adapter.

**Файлы:** `AGENTS.md`

### T0.3 — docs/architecture.md

- [x] Слои: mining_shared → mining_engine → mining_persistence_sqlite,
  mining_bevy_app.
- [x] Диаграмма зависимостей (текстовая).
- [x] Правило: engine не зависит от Bevy/SQLite/render.
- [x] Правило: bevy_app взаимодействует с engine только через apply/read.

**Файлы:** `docs/architecture.md`

### T0.4 — docs/game-design.md

- [x] Концепция: idle mining, уровни, спуски, ресурсы.
- [x] 12 ресурсов (id, название, базовая редкость, мин. глубина).
- [x] Работники: уровни, merge 2→1, покупка, правило unlock.
- [x] Склады: per-resource, capacity sum, buy/upgrade.
- [x] Заказы: доступность, accepted обязателен, priority_based.
- [x] Смены: 300 ticks, фазы shift_running / shift_planning.
- [x] Карта: чанки 32×32, ленивая генерация, старт 3×3, спуск 3×3.

**Файлы:** `docs/game-design.md`

### T0.5 — docs/engine-api.md

- [x] `GameEngine` trait: apply / read / export_state.
- [x] `EngineCommand` enum (все варианты команд).
- [x] `EngineQuery` enum (все варианты запросов).
- [x] `ApplyResult` / `ReadResult` типы.
- [x] `EngineState` структура.
- [x] Фабрика: `new(config)`, `from_state(state)`.
- [x] События: autosave_requested, remainingTicks.

**Файлы:** `docs/engine-api.md`

### T0.6 — docs/persistence.md

- [x] Схема таблиц SQLite (saves, levels, chunks, cells, cell_components,
  workers, storages, orders, order_requirements).
- [x] Адаптер: read/save, восстановление EngineState.
- [x] Engine не зависит от SQLite.
- [x] Автосейв после смены через событие.

**Файлы:** `docs/persistence.md`

---

## Phase 1 — Shared Types (mining_shared)

### T1.1 — IDs и newtypes

- [x] `ResourceId`, `CellId`, `ChunkId`, `LevelId`, `WorkerId`,
  `StorageId`, `OrderId` — newtype-обёртки над u32/i64 с derive.
- [x] `ChunkCoord`, `CellCoord` — (i32, i32).
- [x] `Money` — i64 cents newtype.
- [x] `Tick` — u64 newtype.

**Файлы:** `crates/mining_shared/src/ids.rs`, `types.rs`

### T1.2 — Ошибки

- [x] `EngineError` enum с thiserror.
- [x] Варианты: InvalidCommand, InvalidPhase, StorageFull, WorkerBusy,
  CellOccupied, Unreachable, NotFound, InvalidState.

**Файлы:** `crates/mining_shared/src/errors.rs`

### T1.3 — Ресурсы: определения

- [x] `ResourceDef { id, name, base_rarity, min_depth }`.
- [x] Таблица 12 ресурсов (enum ResourceKind или константы).
- [x] Уровни: чем глубже, тем больше вероятность редких.

**Файлы:** `crates/mining_shared/src/resources.rs`

### T1.4 — Cell types и компоненты

- [x] `CellKind`: Empty, Deposit, Obstacle, StairsArea.
- [x] `CellComponent { kind: Resource|Rock, resource_id, initial_amount,
  remaining_amount, ratio }`.
- [x] `CellVisibility`: Unknown, Scouted.
- [x] `CellAccessibility`: Unreachable, Reachable.

**Файлы:** `crates/mining_shared/src/cell.rs`

---

## Phase 2 — Engine Core (mining_engine)

### T2.1 — EngineState и конфиги

- [x] `EngineState`: уровни, время, деньги, работники, склады, заказы,
  seed, generator_version.
- [x] `NewGameConfig`: seed_phrase, base_level_size, level_size_multiplier,
  max_level_size, allow_worker_reassignment_during_shift.
- [x] `GamePhase`: ShiftRunning, ShiftPlanning.

**Файлы:** `crates/mining_engine/src/state/mod.rs`, `state/config.rs`

### T2.2 — GameEngine trait и типы команд/запросов

- [x] `GameEngine` trait: apply, read, export_state.
- [x] `EngineCommand` enum: Tick, FastForwardToShiftEnd, StartNextShift,
  DevelopCell, AssignWorker, UnassignWorker, BuyWorker, MergeWorkers,
  BuyStorage, UpgradeStorage, AcceptOrder, DeclineOrder,
  SetOrderPriority, Save, DescendToLevel.
- [x] `EngineQuery` enum: GetCellInfo, GetLevelOverview, GetWorkers,
  GetStorages, GetOrders, GetMoney, GetPhase, GetScoutedArea,
  GetReachableCells.
- [x] `ApplyResult` / `ReadResult`.

**Файлы:** `crates/mining_engine/src/lib.rs`, `commands.rs`, `queries.rs`

### T2.3 — GameEngineImpl::new + from_state

- [x] Конструктор из NewGameConfig.
- [x] Восстановление из EngineState.
- [x] Базовые apply/read заглушки (возвращают ошибку/пусто).

**Файлы:** `crates/mining_engine/src/engine.rs`

---

## Phase 3 — Map Generation

### T3.1 — Seed-based RNG

- [x] Детерминированный RNG из seed_phrase + level + chunkX + chunkY +
  generatorVersion.
- [x] Тест: одинаковый seed → одинаковый чанк.

**Файлы:** `crates/mining_engine/src/generation/rng.rs`

### T3.2 — Chunk model

- [x] `Chunk { coord, cells: [[Cell; 32]; 32] }`.
- [x] Индексация CellCoord → (ChunkCoord, local coord).

**Файлы:** `crates/mining_engine/src/generation/chunk.rs`

### T3.3 — Chunk generator

- [x] Генерация одного чанка по seed.
- [x] Распределение CellKind по вероятностям (зависит от уровня).
- [x] Компоненты клетки: rock + ресурсы по долям.
- [x] Тест: коридоры не шире 3, resource zones могут быть шире.

**Файлы:** `crates/mining_engine/src/generation/generator.rs`

### T3.4 — Level creation

- [x] Создание уровня: 5×5 чанков вокруг центра.
- [x] Стартовая область 3×3 в центральном чанке (пустые клетки).
- [x] Зона спуска 3×3 в одном из нецентральных чанков (StairsArea).
- [x] Тест: спуск существует, гарантия пути start → stairs.

**Файлы:** `crates/mining_engine/src/generation/level.rs`

### T3.5 — Reachability / flood fill

- [x] BFS от входа уровня по проходимым клеткам.
- [x] `reachable_cells: HashSet<CellCoord>`.
- [x] При открытии клетки — пересчёт + раскрытие связных пустот.
- [x] Тест: flood fill корректно открывает связные пустоты.

**Файлы:** `crates/mining_engine/src/simulation/reachability.rs`

### T3.6 — Visibility (scouted radius 5)

- [x] Все клетки в радиусе 5 от reachable → scouted.
- [x] При расширении reachable — расширение scouted.
- [x] Тест: радиус 5 корректно применяется.

**Файлы:** `crates/mining_engine/src/simulation/visibility.rs`

### T3.7 — Lazy chunk generation

- [x] Догенерация соседних чанков при выходе видимости/достижимости
  за границу.
- [x] Цикл до полного покрытия.
- [x] Тест: пересечение границы чанка → догенерация.

**Файлы:** `crates/mining_engine/src/generation/lazy.rs`

---

## Phase 4 — Workers & Mining

### T4.1 — Worker model

- [x] `Worker { id, level, state: Idle|Working|BlockedByStorage }`.
- [x] Скорость разработки по уровню.
- [x] Тест: уровень → скорость.

**Файлы:** `crates/mining_engine/src/workers/model.rs`

### T4.2 — Cell development cost

- [x] Трудоёмкость = f(depth, distance_from_entrance, cell_kind,
  resource_type).
- [x] Базовая трудоёмкость растёт с глубиной.
- [x] Тест: deeper level → higher cost; farther → higher.

**Файлы:** `crates/mining_engine/src/simulation/cost.rs`

### T4.3 — Worker assignment

- [x] AssignWorker: валидация — клетка смежная с reachable, работник свободен,
  клетка не занята (для placement), max 4 на одну closed cell.
- [x] UnassignWorker: без штрафа, прогресс сохраняется.
- [x] Конфиг allowWorkerReassignmentDuringShift.
- [x] Тест: назначение, конфликт занятости, max 4.

**Файлы:** `crates/mining_engine/src/workers/assignment.rs`

### T4.4 — Tick-based mining

- [x] За tick: progress += sum(worker_speeds).
- [x] При completion: добыча компонентов пропорционально ratio.
- [x] Порода исчезает. Ресурс → на склад если есть место.
- [x] Если склад ресурса полон — ресурс остаётся, пропорции пересчитываются.
- [x] Если все ресурсы заблокированы — workers idle.
- [x] Тест: пропорциональная добыча, storage-full приостановка.

**Файлы:** `crates/mining_engine/src/simulation/mining.rs`

### T4.5 — Buy & merge workers

- [x] BuyWorker: за деньги, уровень = max(1, highestUnlocked - 2).
- [x] MergeWorkers: 2 свободных одного уровня → 1 следующего.
- [x] Тест: покупка, merge, правила unlock.

**Файлы:** `crates/mining_engine/src/workers/management.rs`

---

## Phase 5 — Storage

### T5.1 — Storage model

- [x] `Storage { id, resource_id, level, capacity, stored_amount }`.
- [x] Per-resource. Capacity суммируется по складам ресурса.
- [x] Тест: суммарная вместимость.

**Файлы:** `crates/mining_engine/src/storage/model.rs`

### T5.2 — Buy & upgrade storage

- [x] BuyStorage: новый склад для ресурса.
- [x] UpgradeStorage: увеличить level → увеличить capacity.
- [x] Тест: покупка, улучшение, capacity grow.

**Файлы:** `crates/mining_engine/src/storage/management.rs`

### T5.3 — Storage-full logic

- [x] При добыче: проверка free capacity per resource.
- [x] Ресурс не добывается если склад полон.
- [x] Остальные ресурсы продолжают добываться.
- [x] Тест: partial storage, full storage.

**Файлы:** `crates/mining_engine/src/storage/availability.rs`

---

## Phase 6 — Orders

### T6.1 — Order generation

- [x] `Order { id, requirements, reward_money, state, expires_at_tick,
  priority }`.
- [x] Генерация заказов (time-limited, dynamic price range).
- [x] Тест: генерация, expiration.

**Файлы:** `crates/mining_engine/src/orders/model.rs`

### T6.2 — Accept / decline / complete

- [x] AcceptOrder: если ресурсы есть → instant complete (списания + деньги).
  Если нет → accepted (обязателен).
- [x] DeclineOrder: только из available.
- [x] Тест: instant complete, accepted mandatory.

**Файлы:** `crates/mining_engine/src/orders/management.rs`

### T6.3 — Shift-end allocation

- [x] В конце смены: распределение ресурсов между active orders.
- [x] priority_based mode.
- [x] Тест: распределение по приоритету, partial fulfillment.

**Файлы:** `crates/mining_engine/src/orders/allocation.rs`

---

## Phase 7 — Time & Phases

### T7.1 — Tick system

- [x] `apply(Tick { ticks_passed })`.
- [x] 1 tick = 1 секунда. 1 смена = 300 ticks.
- [x] Не перескакивать через смену: обработать до конца смены,
  вернуть remainingTicks.
- [x] Тест: tick до границы смены, через границу.

**Файлы:** `crates/mining_engine/src/time/tick.rs`

### T7.2 — Phase management

- [x] GamePhase: ShiftRunning, ShiftPlanning.
- [x] FastForwardToShiftEnd: только оставшиеся тики текущей смены.
- [x] StartNextShift: только из ShiftPlanning.
- [x] Запрет management commands в ShiftRunning.
- [x] Тест: переход фаз, запреты.

**Файлы:** `crates/mining_engine/src/time/phase.rs`

### T7.3 — Autosave event

- [x] После завершения смены → событие autosave_requested.
- [x] ApplyResult содержит events.
- [x] Тест: событие после смены.

**Файлы:** `crates/mining_engine/src/time/events.rs`

---

## Phase 8 — Persistence (mining_persistence_sqlite)

### T8.1 — SQLite migrations

- [x] Таблицы: saves, levels, chunks, cells, cell_components, workers,
  storages, orders, order_requirements.
- [x] Схема без JSON blob (только метаданные в JSON).
- [x] Тест: миграции применяются.

**Файлы:** `crates/mining_persistence_sqlite/src/migrations/`

### T8.2 — Repositories (read)

- [x] Чтение таблиц → восстановление EngineState.
- [x] Тест: save → load → state совпадает.

**Файлы:** `crates/mining_persistence_sqlite/src/repositories/`

### T8.3 — Repositories (write)

- [x] Сохранение EngineState → SQLite.
- [x] Тест: round-trip save/load.

**Файлы:** `crates/mining_persistence_sqlite/src/repositories/`

### T8.4 — Adapter API

- [x] `PersistenceAdapter::save(state, db_path)`.
- [x] `PersistenceAdapter::load(db_path) -> EngineState`.
- [x] Engine не зависит от SQLite.
- [x] Тест: полный round-trip.

**Файлы:** `crates/mining_persistence_sqlite/src/lib.rs`

---

## Phase 9 — Bevy App (mining_bevy_app)

### T9.1 — Bevy skeleton + engine resource

- [x] Bevy App, окно, Camera2D.
- [x] EngineState в Resource, Deref to GameEngine.
- [x] Тест: запускается без паники (headless smoke test).

**Файлы:** `crates/mining_bevy_app/src/main.rs`, `plugins/`

### T9.2 — Grid rendering

- [x] Отрисовка чанков/клеток через sprites или Shape.
- [x] Цвета по CellKind, иконки ресурсов.
- [x] Тест: визуальный smoke (screenshots optional).

**Файлы:** `crates/mining_bevy_app/src/rendering/`

### T9.3 — Input → apply

- [x] Клик по клетке → DevelopCell / AssignWorker.
- [x] UI кнопки → BuyWorker, MergeWorkers, BuyStorage, etc.
- [x] Тест: input → command dispatched.

**Файлы:** `crates/mining_bevy_app/src/input/`

### T9.4 — UI panels

- [x] Панель ресурсов, работников, складов, заказов.
- [x] Фазозависимые кнопки (gating в ShiftRunning).
- [x] Тест: UI рендерится.

**Файлы:** `crates/mining_bevy_app/src/ui/`

### T9.5 — Tick loop + autosave

- [x] Системный таймер → apply(Tick).
- [x] Обработка autosave_requested → вызов persistence adapter.
- [x] Тест: tick loop, autosave triggers.

**Файлы:** `crates/mining_bevy_app/src/application/`

---

## Phase 10 — Integration & Polish

### T10.1 — End-to-end gameplay test

- [x] Тест: новый game → tick до конца смены → планирование →
  покупка → следующая смена → descend.
- [x] Тест: full save/load в середине.

**Файлы:** `crates/mining_engine/tests/e2e.rs`

### T10.2 — Balance config externalization

- [x] Все числовые коэффициенты в NewGameConfig / BalanceConfig.
- [x] Файл конфига (TOML или код).

**Файлы:** `crates/mining_engine/src/state/balance.rs`

### T10.3 — Documentation final pass

- [x] Проверить AGENTS.md, docs/* на актуальность.
- [x] README.md с инструкцией запуска.

**Файлы:** `README.md`

---

## Открытые вопросы (решить до реализации соответствующих фаз)

1. Переназначение работников во время смены — вынести в конфиг
   (T4.3).
2. Точные числовые коэффициенты баланса (Phase 10 / T10.2).
3. Конкретный SQLite runtime — rusqlite (T8.1).
4. UI-фреймворк Bevy — bevy_ui / egui (T9.4).

---

## Текущий статус

**Активная задача:** T5.1 — Storage model (Phase 5)
**Фаза:** Phase 5
