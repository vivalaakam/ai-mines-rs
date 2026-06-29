//! T2.2 — запросы к engine, результат чтения и view-структуры.
//!
//! Источник: docs/engine-api.md:92-106, 156-173. 9 вариантов `EngineQuery`,
//! `ReadResult` и снимковые view-структуры.

use mining_shared::{
    cell::{CellAccessibility, CellComponent, CellKind, CellVisibility},
    ids::{CellId, LevelId, OrderId, ResourceId, StorageId, WorkerId},
    types::{CellCoord, Money, Tick},
};

use crate::state::{GamePhase, OrderRequirement, OrderStatus, WorkerStatus};

/// Запрос к `GameEngine::read` (docs/engine-api.md:96-106). Только чтение.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineQuery {
    GetCellInfo { cell_id: CellId },
    GetLevelOverview { level_id: LevelId },
    GetWorkers,
    GetStorages,
    GetOrders,
    GetMoney,
    GetPhase,
    GetScoutedArea { level_id: LevelId },
    GetReachableCells { level_id: LevelId },
}

/// Результат `GameEngine::read` (docs/engine-api.md:158-168).
///
/// Содержит только снимок данных; не мутирует состояние.
#[derive(Clone, Debug, PartialEq)]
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

// ---- View-структуры (снимок для read; docs/engine-api.md:98-102) ------------

/// Снимок клетки (docs/engine-api.md:98).
///
/// Не `Eq`: `CellComponent::ratio: f32` не реализует `Eq`.
#[derive(Clone, Debug, PartialEq)]
pub struct CellInfo {
    pub kind: CellKind,
    pub components: Vec<CellComponent>,
    pub visibility: CellVisibility,
    pub accessibility: CellAccessibility,
    pub occupied_by_worker: Option<WorkerId>,
    pub progress: u64,
    pub work_target: u64,
}

/// Обзор уровня (docs/engine-api.md:99).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelOverview {
    pub id: LevelId,
    pub size: u32,
    pub start_cell: CellCoord,
    pub descent_cell: CellCoord,
}

/// Снимок работника (docs/engine-api.md:100).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerView {
    pub id: WorkerId,
    pub level: u32,
    pub status: WorkerStatus,
    pub assigned_cell: Option<CellId>,
}

/// Снимок склада (docs/engine-api.md:101).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageView {
    pub id: StorageId,
    pub resource_id: ResourceId,
    pub upgrade_level: u32,
    pub capacity: u64,
    pub stored_amount: u64,
}

/// Снимок заказа (docs/engine-api.md:102).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderView {
    pub id: OrderId,
    pub requirements: Vec<OrderRequirement>,
    pub reward_money: Money,
    pub status: OrderStatus,
    pub expires_at_tick: Tick,
    pub priority: u32,
}
