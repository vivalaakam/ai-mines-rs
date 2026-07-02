//! Read-side view models and query handlers (Go `lua/read.lua`).

use mining_shared::{
    cell::{CellAccessibility, CellComponent, CellKind, CellVisibility},
    ids::{CellId, LevelId, ResourceId, WorkerId},
    resources::RESOURCES,
    types::{CellCoord, Money, Tick},
};

use crate::state::cell_access::cell_by_coord;
use crate::state::{EngineState, OrderStatus, WorkerStatus};
use crate::workers::model::worker_speed;

/// Viewport rectangle in world cell coordinates (Go `get_level_view.viewport`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 40,
            height: 30,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelBounds {
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LevelViewCell {
    pub id: CellId,
    pub coord: CellCoord,
    pub kind: CellKind,
    pub visibility: CellVisibility,
    pub accessibility: CellAccessibility,
    pub components: Vec<CellComponent>,
    pub occupied_by_worker: Option<WorkerId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelViewWorker {
    pub id: WorkerId,
    pub worker_level: u32,
    pub status: WorkerStatus,
    pub target_cell: Option<CellId>,
    pub position_cell: Option<CellId>,
    pub position: Option<CellCoord>,
    pub speed: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LevelView {
    pub level_id: LevelId,
    pub depth: u32,
    pub stairs_reachable: bool,
    pub next_level_id: Option<LevelId>,
    pub cells: Vec<LevelViewCell>,
    pub workers: Vec<LevelViewWorker>,
    pub bounds: Option<LevelBounds>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameTimeView {
    pub tick: Tick,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkersSnapshot {
    pub workers: Vec<WorkerDetailView>,
    pub highest_unlocked_worker_level: u32,
    pub next_purchasable_worker_level: u32,
    pub next_purchase_cost: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerDetailView {
    pub id: WorkerId,
    pub level: u32,
    pub status: WorkerStatus,
    pub assigned_cell: Option<CellId>,
    pub target_cell: Option<CellId>,
    pub speed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrdersSnapshot {
    pub orders: Vec<crate::queries::OrderView>,
    pub tick: Tick,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceSnapshot {
    pub id: ResourceId,
    pub name: &'static str,
    pub rarity: u32,
    pub unlock_depth: u32,
    pub total_stored: u64,
    pub total_capacity: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourcesSnapshot {
    pub resources: Vec<ResourceSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerSummary {
    pub money: Money,
    pub highest_unlocked_worker_level: u32,
    pub worker_count: u32,
    pub tick: Tick,
}

pub fn get_game_time(state: &EngineState) -> GameTimeView {
    GameTimeView { tick: state.tick }
}

pub fn get_level_view(
    state: &EngineState,
    level_id: LevelId,
    viewport: Viewport,
) -> Option<LevelView> {
    let level = state.levels.get(&level_id)?;
    let mut cells = Vec::new();
    let w = viewport.width as i32;
    let h = viewport.height as i32;
    for x in viewport.x..viewport.x + w {
        for y in viewport.y..viewport.y + h {
            let coord = CellCoord::new(x, y);
            let Some(cell) = cell_by_coord(state, level_id, coord) else {
                continue;
            };
            if cell.visibility == CellVisibility::Scouted {
                cells.push(LevelViewCell {
                    id: cell.id,
                    coord,
                    kind: cell.kind,
                    visibility: cell.visibility,
                    accessibility: cell.accessibility,
                    components: cell.components.clone(),
                    occupied_by_worker: cell.occupied_by_worker,
                });
            } else {
                cells.push(LevelViewCell {
                    id: CellId::new(0),
                    coord,
                    kind: CellKind::Empty,
                    visibility: CellVisibility::Unknown,
                    accessibility: CellAccessibility::Unreachable,
                    components: Vec::new(),
                    occupied_by_worker: None,
                });
            }
        }
    }

    let mut workers = Vec::new();
    for w in state.workers.values() {
        if worker_on_level(state, w.id, level_id) {
            let position_cell = w.assigned_cell;
            let position = position_cell.and_then(|id| state.cell_index.get(&id).map(|(_, c)| *c));
            workers.push(LevelViewWorker {
                id: w.id,
                worker_level: w.level,
                status: w.state,
                target_cell: w.target_cell,
                position_cell,
                position,
                speed: worker_speed(w.level),
            });
        }
    }
    workers.sort_by_key(|w| w.id);

    Some(LevelView {
        level_id,
        depth: level.depth,
        stairs_reachable: level.stairs_reachable,
        next_level_id: level.next_level_id,
        cells,
        workers,
        bounds: compute_bounds(state, level_id),
    })
}

pub fn get_workers_snapshot(state: &EngineState) -> WorkersSnapshot {
    let highest = state.highest_unlocked_worker_level;
    let next_purchasable = if highest <= 2 { 1 } else { highest - 2 };
    let next_purchase_cost = crate::state::BalanceConfig::default()
        .base_worker_price_cents
        .saturating_mul(i64::from(next_purchasable))
        .saturating_mul(i64::from(next_purchasable));
    let mut workers: Vec<_> = state
        .workers
        .values()
        .map(|w| WorkerDetailView {
            id: w.id,
            level: w.level,
            status: w.state,
            assigned_cell: w.assigned_cell,
            target_cell: w.target_cell,
            speed: worker_speed(w.level),
        })
        .collect();
    workers.sort_by_key(|w| w.id);
    WorkersSnapshot {
        workers,
        highest_unlocked_worker_level: highest,
        next_purchasable_worker_level: next_purchasable,
        next_purchase_cost,
    }
}

pub fn get_orders_snapshot(state: &EngineState, status: OrderStatus) -> OrdersSnapshot {
    let mut orders: Vec<_> = state
        .orders
        .values()
        .filter(|o| o.status == status)
        .map(super::queries::order_to_view)
        .collect();
    orders.sort_by_key(|o| o.id);
    OrdersSnapshot {
        orders,
        tick: state.tick,
    }
}

pub fn get_resources_snapshot(state: &EngineState) -> ResourcesSnapshot {
    let resources = RESOURCES
        .iter()
        .map(|def| ResourceSnapshot {
            id: def.id,
            name: def.name,
            rarity: def.base_rarity,
            unlock_depth: def.min_depth,
            total_stored: total_stored(state, def.id),
            total_capacity: total_capacity(state, def.id),
        })
        .collect();
    ResourcesSnapshot { resources }
}

pub fn get_player_summary(state: &EngineState) -> PlayerSummary {
    PlayerSummary {
        money: state.money,
        highest_unlocked_worker_level: state.highest_unlocked_worker_level,
        worker_count: state.workers.len() as u32,
        tick: state.tick,
    }
}

fn worker_on_level(state: &EngineState, worker_id: WorkerId, level_id: LevelId) -> bool {
    let Some(worker) = state.workers.get(&worker_id) else {
        return false;
    };
    worker
        .target_cell
        .or(worker.assigned_cell)
        .and_then(|id| state.cell_index.get(&id).map(|(lvl, _)| *lvl))
        == Some(level_id)
}

fn compute_bounds(state: &EngineState, level_id: LevelId) -> Option<LevelBounds> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut any = false;
    const CHUNK: i32 = 32;
    for (lid, cc) in state.chunks.keys() {
        if *lid != level_id {
            continue;
        }
        any = true;
        let ox = cc.0 * CHUNK;
        let oy = cc.1 * CHUNK;
        min_x = min_x.min(ox);
        min_y = min_y.min(oy);
        max_x = max_x.max(ox + CHUNK - 1);
        max_y = max_y.max(oy + CHUNK - 1);
    }
    any.then_some(LevelBounds {
        min_x,
        min_y,
        max_x,
        max_y,
    })
}

fn total_stored(state: &EngineState, resource_id: ResourceId) -> u64 {
    state
        .storages
        .values()
        .filter(|s| s.resource_id == resource_id)
        .map(|s| s.stored_amount)
        .sum()
}

fn total_capacity(state: &EngineState, resource_id: ResourceId) -> u64 {
    state
        .storages
        .values()
        .filter(|s| s.resource_id == resource_id)
        .map(|s| s.capacity)
        .sum()
}
