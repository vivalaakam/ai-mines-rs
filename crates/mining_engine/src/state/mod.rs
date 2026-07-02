//! T2.1 — авторитетное состояние игры.
//!
//! Источник: docs/engine-api.md, ai-mines-go/lua/state.lua.

pub mod cell_access;
pub mod config;

pub use config::{BalanceConfig, NewGameConfig, OrderAllocationMode, RulesConfig};

use std::collections::{HashMap, HashSet};

use mining_shared::{
    cell::{CellAccessibility, CellComponent, CellKind, CellVisibility},
    ids::{CellId, LevelId, OrderId, ResourceId, StorageId, WorkerId},
    types::{CellCoord, ChunkCoord, Money, Tick},
};

use crate::generation::chunk::Chunk;

/// Авторитетное состояние игры.
#[derive(Clone, Debug)]
pub struct EngineState {
    pub seed_phrase: String,
    pub generator_version: u32,
    pub tick: Tick,
    pub money: Money,
    pub rules_config: RulesConfig,
    pub highest_unlocked_worker_level: u32,

    pub levels: HashMap<LevelId, LevelState>,
    pub chunks: HashMap<(LevelId, ChunkCoord), Chunk>,
    pub cell_index: HashMap<CellId, (LevelId, CellCoord)>,
    pub next_cell_id: u32,
    pub workers: HashMap<WorkerId, Worker>,
    pub next_worker_id: u32,
    pub storages: HashMap<StorageId, StorageState>,
    pub orders: HashMap<OrderId, OrderState>,
    pub unlocked_resources: HashSet<ResourceId>,
    pub reachable_cells: HashMap<LevelId, HashSet<CellCoord>>,
    pub scouted_cells: HashMap<LevelId, HashSet<CellCoord>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelState {
    pub id: LevelId,
    pub depth: u32,
    pub size: u32,
    pub start_cell: CellCoord,
    pub descent_cell: CellCoord,
    pub is_current: bool,
    pub stairs_reachable: bool,
    pub next_level_id: Option<LevelId>,
}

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
    pub progress: u64,
    pub work_target: u64,
}

pub use crate::workers::model::{Worker, WorkerStatus};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageState {
    pub id: StorageId,
    pub resource_id: ResourceId,
    pub upgrade_level: u32,
    pub capacity: u64,
    pub stored_amount: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum OrderStatus {
    #[default]
    Available,
    Accepted,
    Completed,
    Expired,
    Declined,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderRequirement {
    pub resource_id: ResourceId,
    pub required_amount: u64,
    pub delivered_amount: u64,
    pub price_per_unit: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderState {
    pub id: OrderId,
    pub requirements: Vec<OrderRequirement>,
    pub reward_money: Money,
    pub status: OrderStatus,
    pub expires_at_tick: Tick,
    pub priority: u32,
}
