# Engine API — ai-mines-rs

> Публичный контракт `mining_engine`. Источник требований: `SYSTEM.md`
> (§3, §6–§14, §16.3, §16.5), `REQUIREMENTS.md`. Имена enum-вариантов —
> PascalCase, поля структур — snake_case (Rust). Конкретные формы
> `ApplyResult` / `ReadResult` / `EngineEvent` в источниках структурно не
> заданы — зафиксированы здесь впервые (канон вариантов — `TASKS.md` T2.2).

## GameEngine trait и фабрика

`SYSTEM.md` §16.3 (дословно):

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

Поведение (`REQUIREMENTS.md`:93–95):

- `apply` — синхронный: сразу проверяет команду, применяет к состоянию,
  возвращает результат. Все изменения состояния — только через `apply`.
  UI/render не имеет права менять состояние напрямую.
- `read` — только чтение; **не имеет права досчитывать время или менять
  состояние**. Time-based механики (работники, добыча, склады, смены, заказы)
  обновляются только через `apply(Tick { .. })`.
- `export_state` — снимок авторитетного состояния для сохранения через
  persistence adapter.

`mining_engine` — чистая Rust-библиотека, не импортирует `bevy`, rendering
типы, window/input API, SQLite-драйвер (`SYSTEM.md` §16.3, §16.5).

## NewGameConfig

```rust
pub struct NewGameConfig {
    pub seed_phrase: String,
    pub base_level_size: u32,
    pub level_size_multiplier: f32, // MVP: 1.10 (REQUIREMENTS.md:63)
    pub max_level_size: u32,
    pub allow_worker_reassignment_during_shift: bool,
}
```

- `seed_phrase` — источник генерации всех уровней (`REQUIREMENTS.md`:59;
  seed чанка = `seed_phrase + level_depth + chunk_x + chunk_y +
  generator_version`, `SYSTEM.md`:86).
- `base_level_size` / `level_size_multiplier` / `max_level_size` — формула
  роста размера уровня (`REQUIREMENTS.md`:61–63).
- `allow_worker_reassignment_during_shift` — правило переназначения
  работников во время смены; открытый вопрос, вынесен в конфиг
  (`SYSTEM.md`:215, T4.3).

Числовые коэффициенты баланса — `BalanceConfig` (T10.2).

## EngineCommand

15 вариантов (`TASKS.md` T2.2). Фазовые ограничения (`REQUIREMENTS.md`:113,117;
`SYSTEM.md` §12): management-команды разрешены только в `shift_planning`, в
`shift_running` отклоняются.

| Вариант | Аргументы | Фаза | Назначение |
|---------|-----------|------|-----------|
| `Tick { ticks_passed }` | `u64` | running | продвинуть время (до конца смены) |
| `FastForwardToShiftEnd` | — | running | ускорить до конца текущей смены |
| `StartNextShift` | — | planning | начать следующую смену |
| `DevelopCell { cell_id }` | `CellId` | depends | начать разработку закрытой клетки назначенными работниками |
| `AssignWorker { worker_id, cell_id }` | `WorkerId`, `CellId` | depends | назначить свободного работника на клетку |
| `UnassignWorker { worker_id }` | `WorkerId` | depends | снять работника без штрафа, прогресс сохраняется |
| `BuyWorker` | — | planning | купить работника (уровень по правилу unlock) |
| `MergeWorkers { a, b }` | `WorkerId`, `WorkerId` | planning | 2 свободных одного уровня → 1 следующего |
| `BuyStorage { resource_id }` | `ResourceId` | planning | новый склад для ресурса |
| `UpgradeStorage { storage_id }` | `StorageId` | planning | увеличить level → capacity |
| `AcceptOrder { order_id }` | `OrderId` | planning | принять заказ (instant complete если ресурсы есть, иначе accepted) |
| `DeclineOrder { order_id }` | `OrderId` | planning | отклонить только из `available` |
| `SetOrderPriority { order_id, priority }` | `OrderId`, `u32` | planning | выставить приоритет заказа |
| `Save` | — | planning | ручное сохранение (engine возвращает результат; внешний слой вызывает persistence adapter) |
| `DescendToLevel` | — | planning | спуск на следующий уровень после расчистки пути к зоне спуска 3×3 |

`depends` для `DevelopCell`/`AssignWorker`/`UnassignWorker` — управляются
конфигом `allow_worker_reassignment_during_shift` (T4.3): по умолчанию
назначение/разработка — в `shift_running` (наблюдение + бурение), а
перераспределение во время смены — по конфигу.

## EngineQuery

9 вариантов (`TASKS.md` T2.2). Все только читают состояние.

| Вариант | Возвращает |
|---------|-----------|
| `GetCellInfo { cell_id }` | тип клетки, компоненты (порода/ресурсы, amounts, ratio), видимость, достижимость, занятость, прогресс разработки |
| `GetLevelOverview { level_id }` | обзор уровня (размер, старт, спуск, статистика) |
| `GetWorkers` | список работников: id, уровень, состояние (Idle/Working/BlockedByStorage), назначение |
| `GetStorages` | список складов: id, resource_id, level, capacity, stored_amount |
| `GetOrders` | список заказов: id, requirements, reward_money, state, expires_at_tick, priority |
| `GetMoney` | текущие деньги (Money, i64 cents) |
| `GetPhase` | текущая GamePhase |
| `GetScoutedArea { level_id }` | клетки в состоянии `scouted` (видимость радиус 5) |
| `GetReachableCells { level_id }` | множество достижимых клеток (flood fill от входа) |

## ApplyResult

```rust
pub struct ApplyResult {
    pub ok: bool,
    pub error: Option<EngineError>,      // mining_shared::errors
    pub remaining_ticks: u64,           // для Tick: неиспользованные тики через границу смены
    pub events: Vec<EngineEvent>,       // события, возникшие при apply
}
```

- `remaining_ticks` — **поле результата** `apply(Tick{..})`, не событие. Если
  до конца смены осталось меньше тиков, чем передано, engine обрабатывает
  только остаток, завершает смену и возвращает неиспользованные тики
  (`SYSTEM.md`:68, `REQUIREMENTS.md`:109). Правило: один `tick` не обрабатывает
  больше одной границы смены (`REQUIREMENTS.md`:109).
- `events` — события, сгенерированные командой (см. ниже).
- `ok`/`error` — успех или `EngineError` (InvalidCommand, InvalidPhase,
  StorageFull, WorkerBusy, CellOccupied, Unreachable, NotFound, InvalidState
  — `mining_shared::errors`, T1.2).

## EngineEvent

События, возвращаемые `ApplyResult`. Имя `EngineEvent` не в источниках —
норма для Rust enum; литерал события из `SYSTEM.md` §14.

```rust
pub enum EngineEvent {
    /// Смена завершена; внешний application layer должен сохранить состояние
    /// через persistence adapter (SYSTEM.md §14).
    AutosaveRequested { reason: ShiftCompletedReason },
}

/// Причина запроса автосейва. Канон литерала — `shift_completed` (§14).
pub enum ShiftCompletedReason {
    ShiftCompleted,
}
```

- `AutosaveRequested { reason: "shift_completed" }` — после завершения смены
  (`SYSTEM.md`:371–375, `REQUIREMENTS.md`:107). Engine сам не пишет в SQLite;
  application layer (`mining_bevy_app/src/application/`) обрабатывает событие
  и вызывает `mining_persistence_sqlite`.

Триггеры сохранения (`SYSTEM.md`:364–367): ручное (`Save`) + автоматическое
после каждой смены (`AutosaveRequested`).

## ReadResult

```rust
pub enum ReadResult {
    CellInfo(CellInfo),
    LevelOverview(LevelOverview),
    Workers(Vec<WorkerView>),
    Storages(Vec<StorageView>),
    Orders(Vec<OrderView>),
    Money(Money),
    Phase(GamePhase),
    ScoutedArea(Vec<CellCoord>),
    ReachableCells(Vec<CellCoord>),
}
```

Содержит только снимок данных; не мутирует состояние (`REQUIREMENTS.md`:95).
Точные типы view-структур (`CellInfo`, `WorkerView`, …) — реализация в
`crates/mining_engine/src/queries.rs` (T2.2).

## EngineState

Снимок авторитетного состояния для сохранения/восстановления
(`SYSTEM.md` §13:334–349, T2.1):

```rust
pub struct EngineState {
    pub seed_phrase: String,
    pub generator_version: u32,
    pub tick: Tick,              // игровое время (u64)
    pub phase: GamePhase,        // текущая фаза (восстанавливается через from_state)
    pub money: Money,            // i64 cents
    pub levels: ...,             // открытые уровни
    pub chunks: ...,             // сгенерированные чанки
    pub cells: ...,              // клетки (тип, компоненты, остатки, видимость, достижимость, занятость, прогресс)
    pub workers: ...,
    pub storages: ...,
    pub orders: ...,
    pub unlocked_resources: ..., // открытые ресурсы
}
```

Save-state обязан хранить все сгенерированные чанки и состояние всех клеток;
при загрузке карта не пересоздаётся поверх сохранённых данных
(`REQUIREMENTS.md`:101). `reachable_cells` и scouted-зоны — отдельные поля
состояния, обслуживаются lazy-догенерацией (T3.5–T3.7).

Сохранение структурное, не JSON-blob; таблицы SQLite (`SYSTEM.md`:322):
`saves, levels, chunks, cells, cell_components, workers, storages, orders,
order_requirements`. Подробности — `docs/persistence.md` (T0.6).

## GamePhase

```rust
pub enum GamePhase {
    ShiftRunning,   // "shift_running"
    ShiftPlanning,   // "shift_planning"
}
```

(`SYSTEM.md`:72–76, T2.1). В `shift_planning` время остановлено; следующая
смена — только после `StartNextShift` (`SYSTEM.md`:78,
`REQUIREMENTS.md`:111).

| Фаза | apply | read |
|------|-------|------|
| `ShiftRunning` | `Tick`, `FastForwardToShiftEnd` (наблюдение + бурение по конфигу) | все запросы |
| `ShiftPlanning` | `StartNextShift`, `BuyWorker`, `MergeWorkers`, `BuyStorage`, `UpgradeStorage`, `AcceptOrder`, `DeclineOrder`, `SetOrderPriority`, `Save`, `DescendToLevel` | все запросы |

Management-команды в `ShiftRunning` отклоняются с `EngineError::InvalidPhase`
(`REQUIREMENTS.md`:117).