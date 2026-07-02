//! T2.2 — запросы к engine, результат чтения и view-структуры.

use mining_shared::{
    cell::{CellAccessibility, CellComponent, CellKind, CellVisibility},
    ids::{CellId, LevelId, OrderId, ResourceId, StorageId, WorkerId},
    types::{CellCoord, Money, Tick},
};

use crate::read::{
    GameTimeView, LevelView, OrdersSnapshot, PlayerSummary, ResourcesSnapshot, Viewport,
    WorkersSnapshot,
};
use crate::state::{OrderRequirement, OrderStatus, WorkerStatus};

/// Запрос к `GameEngine::read` (Go `lua/read.lua`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineQuery {
    GetCellInfo {
        cell_id: CellId,
    },
    GetLevelOverview {
        level_id: LevelId,
    },
    GetLevelView {
        level_id: LevelId,
        viewport: Viewport,
    },
    GetGameTime,
    GetWorkers,
    GetStorages,
    GetOrders,
    GetAvailableOrders,
    GetActiveOrders,
    GetResources,
    GetPlayerSummary,
    GetMoney,
    GetScoutedArea {
        level_id: LevelId,
    },
    GetReachableCells {
        level_id: LevelId,
    },
}

/// Результат `GameEngine::read`.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadResult {
    CellInfo(CellInfo),
    LevelOverview(LevelOverview),
    LevelView(LevelView),
    GameTime(GameTimeView),
    Workers(WorkersSnapshot),
    Storages(Vec<StorageView>),
    Orders(Vec<OrderView>),
    AvailableOrders(OrdersSnapshot),
    ActiveOrders(OrdersSnapshot),
    Resources(ResourcesSnapshot),
    PlayerSummary(PlayerSummary),
    Money(Money),
    ScoutedArea(Vec<CellCoord>),
    ReachableCells(Vec<CellCoord>),
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelOverview {
    pub id: LevelId,
    pub depth: u32,
    pub size: u32,
    pub start_cell: CellCoord,
    pub descent_cell: CellCoord,
    pub stairs_reachable: bool,
    pub next_level_id: Option<LevelId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerView {
    pub id: WorkerId,
    pub level: u32,
    pub status: WorkerStatus,
    pub assigned_cell: Option<CellId>,
    pub target_cell: Option<CellId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageView {
    pub id: StorageId,
    pub resource_id: ResourceId,
    pub upgrade_level: u32,
    pub capacity: u64,
    pub stored_amount: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderView {
    pub id: OrderId,
    pub requirements: Vec<OrderRequirement>,
    pub reward_money: Money,
    pub status: OrderStatus,
    pub expires_at_tick: Tick,
    pub priority: u32,
}

pub(crate) fn order_to_view(o: &crate::state::OrderState) -> OrderView {
    OrderView {
        id: o.id,
        requirements: o.requirements.clone(),
        reward_money: o.reward_money,
        status: o.status,
        expires_at_tick: o.expires_at_tick,
        priority: o.priority,
    }
}
