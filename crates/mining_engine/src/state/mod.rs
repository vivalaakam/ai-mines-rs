//! T2.1 — авторитетное состояние игры и фаза смены.
//!
//! Источник: docs/engine-api.md:175-217, TASKS.md T2.1.
//!
//! Подсостояния (LevelState/CellState/WorkerState/StorageState/OrderState/
//! OrderRequirement) определены ниже как минимальные stub'ы,
//! чтобы `EngineState` компилировался. Полные модели вводятся позже:
//!   - Chunk       → T3.2 (`generation/chunk.rs`) — уже введён
//!   - LevelState  → T3.4 (`generation/level.rs`)
//!   - CellState   → T3.2/T4.4 (поля готовы, наполнение — T4.4)
//!   - WorkerState → T4.1 (`workers/model.rs`)
//!   - StorageState→ T5.1 (`storage/model.rs`)
//!   - OrderState/OrderRequirement → T6.1 (`orders/model.rs`)
//!
//! При их вводе соответствующие stub'ы здесь удаляются, а поля `EngineState`
//! переключаются на полные типы.

pub mod config;

pub use config::NewGameConfig;

use std::collections::{HashMap, HashSet};

use mining_shared::{
    cell::{CellAccessibility, CellComponent, CellKind, CellVisibility},
    ids::{CellId, LevelId, OrderId, ResourceId, StorageId, WorkerId},
    types::{CellCoord, ChunkCoord, Money, Tick},
};

use crate::generation::chunk::Chunk;

/// Фаза смены (docs/engine-api.md:206-217).
///
/// В `ShiftPlanning` время остановлено; следующая смена — только после
/// `StartNextShift`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum GamePhase {
    /// Смена идёт; разрешены `Tick`, `FastForwardToShiftEnd`.
    /// Переназначение работников (`AssignWorker`/`UnassignWorker`) — по
    /// конфигу `allow_worker_reassignment_during_shift`.
    #[default]
    ShiftRunning,
    /// Планирование; management-команды разрешены, время остановлено.
    ShiftPlanning,
}

/// Авторитетное состояние игры (docs/engine-api.md:180-194).
///
/// Снимок для сохранения/восстановления через persistence adapter. Map-ключи
/// соответствуют PK таблиц SQLite (docs/persistence.md).
#[derive(Clone, Debug)]
pub struct EngineState {
    pub seed_phrase: String,
    pub generator_version: u32,
    pub tick: Tick,
    pub phase: GamePhase,
    pub money: Money,

    /// Открытые уровни, ключ = `LevelId` (= depth).
    pub levels: HashMap<LevelId, LevelState>,
    /// Сгенерированные чанки (lazy generation), ключ = (уровень, координата).
    /// Источник истины по клеткам уровня.
    pub chunks: HashMap<(LevelId, ChunkCoord), Chunk>,
    /// Обратный индекс: CellId → (уровень, глобальная координата клетки).
    /// Дублирует данные из `Chunk.cells` для O(1)-поиска по CellId; поддерживается
    /// согласованно при генерации/мутациях (T3.3+).
    pub cell_index: HashMap<CellId, (LevelId, CellCoord)>,
    /// Счётчик следующих CellId (последовательная нумерация при генерации T3.3).
    pub next_cell_id: u32,
    /// Работники, ключ = `WorkerId`.
    pub workers: HashMap<WorkerId, WorkerState>,
    /// Склады (per-resource), ключ = `StorageId`.
    pub storages: HashMap<StorageId, StorageState>,
    /// Заказы, ключ = `OrderId`.
    pub orders: HashMap<OrderId, OrderState>,
    /// Открытые игроком ресурсы (множество).
    pub unlocked_resources: HashSet<ResourceId>,
    /// Достижимые клетки уровня (BFS от входа, T3.5), ключ = `LevelId`.
    /// Источник истины для `GetReachableCells`; пересчитывается при открытии
    /// клеток (T4.4). ponytail: полный пересчёт BFS.
    pub reachable_cells: HashMap<LevelId, HashSet<CellCoord>>,
    /// Разведанные клетки уровня (радиус SCOUT_RADIUS от reachable, T3.6),
    /// ключ = `LevelId`. Источник истины для `GetScoutedArea`; пересчитывается
    /// после `refresh_reachable`. ponytail: полный пересчёт, накопление видимости.
    pub scouted_cells: HashMap<LevelId, HashSet<CellCoord>>,
}

// ---- Минимальные stub'ы подсостояний (TODO T3.2/T4.1/T5.1/T6.1) ----------

/// Заглушка уровня. Поля из docs/persistence.md:60-69 (таблица `levels`).
/// Полная модель — T3.4.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelState {
    pub id: LevelId,
    pub size: u32,
    pub start_cell: CellCoord,
    pub descent_cell: CellCoord,
    pub is_current: bool,
}

/// Заглушка клетки. Поля из docs/persistence.md:89-104 (таблица `cells`).
/// `occupied_by_worker` — производный индекс; источник истины —
/// `WorkerState.assigned_cell`. Полная модель — T3.2/T4.4.
#[derive(Clone, Debug, PartialEq)]
pub struct CellState {
    pub id: CellId,
    pub level_id: LevelId,
    pub coord: CellCoord,
    pub kind: CellKind,
    pub visibility: CellVisibility,
    pub accessibility: CellAccessibility,
    pub components: Vec<CellComponent>,
    pub occupied_by_worker: Option<WorkerId>,
    /// Прогресс/цель разработки — форвард-бет на модель T4.4
    /// (docs/persistence.md:111-114 допускает их избыточность, если engine
    /// хранит прогресс только через `remaining_amount` по компонентам).
    pub progress: u64,
    pub work_target: u64,
}

/// Состояние работника (Idle/Working/BlockedByStorage). T4.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum WorkerStatus {
    #[default]
    Idle,
    Working,
    BlockedByStorage,
}

/// Заглушка работника. Поля из TASKS.md T4.1 + docs/persistence.md:134-141.
/// Полная модель (скорость по уровню) — T4.1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerState {
    pub id: WorkerId,
    pub level: u32,
    pub status: WorkerStatus,
    pub assigned_cell: Option<CellId>,
}

/// Заглушка склада. Поля из docs/game-design.md:104-111, persistence.md:146-154.
/// Полная модель (суммарная capacity per resource) — T5.1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageState {
    pub id: StorageId,
    pub resource_id: ResourceId,
    pub upgrade_level: u32,
    pub capacity: u64,
    pub stored_amount: u64,
}

/// Состояние заказа (game-design.md:130-132). T6.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum OrderStatus {
    #[default]
    Available,
    Accepted,
    Completed,
    Expired,
    Declined,
}

/// Требование заказа (persistence.md:171-178). T6.1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderRequirement {
    pub resource_id: ResourceId,
    pub amount: u64,
}

/// Заглушка заказа. Поля из docs/game-design.md:118-126, persistence.md:159-166.
/// Полная модель — T6.1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderState {
    pub id: OrderId,
    pub requirements: Vec<OrderRequirement>,
    pub reward_money: Money,
    pub status: OrderStatus,
    pub expires_at_tick: Tick,
    pub priority: u32,
}
