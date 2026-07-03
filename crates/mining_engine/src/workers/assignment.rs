//! T4.3 — назначение и снятие работников с клетки.
//!
//! Go-reference: `lua/simulation/workers.lua` — explicit target+position,
//! per-side occupancy, `stop_worker`, `assign_worker_to_nearest_cell`.

use std::collections::HashSet;

use mining_shared::{
    cell::CellKind,
    errors::EngineError,
    ids::{CellId, LevelId, WorkerId},
    types::CellCoord,
};

use crate::commands::ApplyResult;
use crate::state::EngineState;
use crate::state::cell_access::{cell_by_coord, cell_by_coord_mut};
use crate::workers::model::{MiningSide, WorkerStatus, side_of};

/// Максимум работников на одну closed-клетку (по одному с каждой стороны).
const MAX_WORKERS_PER_CELL: usize = 4;

/// Смещения соседей (N, S, W, E) — как в Go `neighborOffsets`.
const NEIGHBOR_OFFSETS: [(i32, i32); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];

fn is_passable(kind: CellKind) -> bool {
    matches!(kind, CellKind::Empty | CellKind::StairsArea)
}

fn is_workable_deposit(
    state: &EngineState,
    level: mining_shared::ids::LevelId,
    coord: CellCoord,
) -> bool {
    let Some(cell) = cell_by_coord(state, level, coord) else {
        return false;
    };
    cell.kind == CellKind::Deposit && cell.components.iter().any(|c| c.remaining_amount > 0)
}

fn side_taken(state: &EngineState, target_id: CellId, side: MiningSide) -> bool {
    let Some((level, target_coord)) = state.cell_index.get(&target_id).copied() else {
        return false;
    };
    state.workers.values().any(|w| {
        if w.target_cell != Some(target_id) {
            return false;
        }
        let Some(placement_id) = w.assigned_cell else {
            return false;
        };
        state
            .cell_index
            .get(&placement_id)
            .is_some_and(|(plvl, pc)| *plvl == level && side_of(target_coord, *pc) == Some(side))
    })
}

fn worker_on_level(state: &EngineState, worker_id: WorkerId, level_id: LevelId) -> bool {
    let Some(worker) = state.workers.get(&worker_id) else {
        return false;
    };
    worker
        .assigned_cell
        .or(worker.target_cell)
        .and_then(|id| state.cell_index.get(&id).map(|(lvl, _)| *lvl))
        == Some(level_id)
}

/// Назначить на соседний deposit с текущей placement-клетки (N/S/W/E).
pub fn seek_adjacent_deposit(
    state: &mut EngineState,
    level: LevelId,
    worker_id: WorkerId,
    placement_id: CellId,
    position_coord: CellCoord,
) -> bool {
    for &(dx, dy) in &NEIGHBOR_OFFSETS {
        let neighbor = CellCoord::new(position_coord.0 + dx, position_coord.1 + dy);
        if !is_workable_deposit(state, level, neighbor) {
            continue;
        }
        let Some(cell) = cell_by_coord(state, level, neighbor) else {
            continue;
        };
        if assign_worker_to_target_cell(state, worker_id, cell.id, placement_id).ok {
            return true;
        }
    }
    false
}

/// Работники с placement, но без target, ищут соседний deposit на уровне.
pub fn seek_adjacent_work_all(state: &mut EngineState, level_id: LevelId) {
    let worker_ids: Vec<_> = state.workers.keys().copied().collect();
    for wid in worker_ids {
        let Some(worker) = state.workers.get(&wid) else {
            continue;
        };
        if worker.target_cell.is_some() || worker.assigned_cell.is_none() {
            continue;
        }
        if !worker_on_level(state, wid, level_id) {
            continue;
        }
        let placement_id = worker.assigned_cell.unwrap();
        let Some((_, position_coord)) = state.cell_index.get(&placement_id).copied() else {
            continue;
        };
        seek_adjacent_deposit(state, level_id, wid, placement_id, position_coord);
    }
}

fn assign_from_current_placement_if_adjacent(
    state: &mut EngineState,
    worker_id: WorkerId,
    target_cell_id: CellId,
) -> Option<ApplyResult> {
    let placement_id = state.workers.get(&worker_id)?.assigned_cell?;
    let (_, target_coord) = state.cell_index.get(&target_cell_id).copied()?;
    let (level, position_coord) = state.cell_index.get(&placement_id).copied()?;
    side_of(target_coord, position_coord)?;
    if !is_workable_deposit(state, level, target_coord) {
        return None;
    }
    Some(assign_worker_to_target_cell(
        state,
        worker_id,
        target_cell_id,
        placement_id,
    ))
}
/// Снимок назначения для отката merge (Go `apply.lua` `previousAssignments`).
#[derive(Clone, Copy, Debug)]
pub struct AssignmentSnapshot {
    pub level_id: LevelId,
    pub target_cell: Option<CellId>,
    pub position_cell: Option<CellId>,
}

pub fn snapshot_assignment(state: &EngineState, worker_id: WorkerId) -> Option<AssignmentSnapshot> {
    let w = state.workers.get(&worker_id)?;
    let level_id = w
        .assigned_cell
        .or(w.target_cell)
        .and_then(|id| state.cell_index.get(&id).map(|(lvl, _)| *lvl))?;
    Some(AssignmentSnapshot {
        level_id,
        target_cell: w.target_cell,
        position_cell: w.assigned_cell,
    })
}

pub fn restore_assignment(state: &mut EngineState, worker_id: WorkerId, snap: AssignmentSnapshot) {
    if let (Some(target), Some(position)) = (snap.target_cell, snap.position_cell) {
        let _ = assign_worker_to_target_cell(state, worker_id, target, position);
    } else if let Some(position) = snap.position_cell
        && let Some((_, coord)) = state.cell_index.get(&position).copied()
    {
        crate::workers::management::place_worker_and_seek_work(
            state,
            worker_id,
            snap.level_id,
            coord,
        );
    }
}

/// Снять с клетки, оставить в состоянии «ищет работу».
pub fn prepare_worker_for_reassignment(state: &mut EngineState, worker_id: WorkerId) {
    detach_worker(state, worker_id);
    if let Some(w) = state.workers.get_mut(&worker_id) {
        w.state = WorkerStatus::Working;
    }
}

/// Освободить placement/target без смены `state` (idle/working).
pub fn detach_worker(state: &mut EngineState, worker_id: WorkerId) {
    let Some(worker) = state.workers.get(&worker_id).cloned() else {
        return;
    };
    if let Some(placement_id) = worker.assigned_cell
        && let Some((level, coord)) = state.cell_index.get(&placement_id).copied()
        && let Some(pc) = cell_by_coord_mut(state, level, coord)
    {
        pc.occupied_by_worker = None;
    }
    if let Some(w) = state.workers.get_mut(&worker_id) {
        w.assigned_cell = None;
        w.target_cell = None;
    }
}

/// Остановить работника (Go `stop_worker`): detach, без «idle».
pub fn stop_worker(state: &mut EngineState, worker_id: WorkerId) -> ApplyResult {
    if !state.workers.contains_key(&worker_id) {
        return err(EngineError::NotFound);
    }
    detach_worker(state, worker_id);
    if let Some(w) = state.workers.get_mut(&worker_id) {
        w.state = WorkerStatus::Working;
    }
    ok()
}

/// Явное назначение: target Deposit + placement Empty/reachable (Go `assign_worker`).
pub fn assign_worker_to_target_cell(
    state: &mut EngineState,
    worker_id: WorkerId,
    target_cell_id: CellId,
    position_cell_id: CellId,
) -> ApplyResult {
    let worker = match state.workers.get(&worker_id) {
        Some(w) => w,
        None => return err(EngineError::NotFound),
    };
    if worker.target_cell.is_some()
        || worker
            .assigned_cell
            .is_some_and(|id| id != position_cell_id)
    {
        prepare_worker_for_reassignment(state, worker_id);
    }

    let worker = match state.workers.get(&worker_id) {
        Some(w) => w,
        None => return err(EngineError::NotFound),
    };
    if worker.target_cell.is_some() {
        return err(EngineError::WorkerBusy);
    }

    let (level, target_coord) = match state.cell_index.get(&target_cell_id).copied() {
        Some(v) => v,
        None => return err(EngineError::NotFound),
    };
    let (pos_level, position_coord) = match state.cell_index.get(&position_cell_id).copied() {
        Some(v) => v,
        None => return err(EngineError::NotFound),
    };
    if level != pos_level {
        return err(EngineError::InvalidCommand);
    }

    if !is_workable_deposit(state, level, target_coord) {
        return err(EngineError::InvalidCommand);
    }

    let position = match cell_by_coord(state, level, position_coord) {
        Some(c) => c,
        None => return err(EngineError::NotFound),
    };
    if !is_passable(position.kind) {
        return err(EngineError::InvalidCommand);
    }
    let reachable = state
        .reachable_cells
        .get(&level)
        .is_some_and(|s| s.contains(&position_coord));
    if !reachable {
        return err(EngineError::Unreachable);
    }
    if position
        .occupied_by_worker
        .is_some_and(|id| id != worker_id)
    {
        return err(EngineError::CellOccupied);
    }

    let side = match side_of(target_coord, position_coord) {
        Some(s) => s,
        None => return err(EngineError::InvalidCommand),
    };
    if side_taken(state, target_cell_id, side) {
        return err(EngineError::CellOccupied);
    }

    let count = state
        .workers
        .values()
        .filter(|w| w.target_cell == Some(target_cell_id))
        .count();
    if count >= MAX_WORKERS_PER_CELL {
        return err(EngineError::InvalidCommand);
    }

    if worker.assigned_cell.is_none()
        && let Some(pc) = cell_by_coord_mut(state, level, position_coord)
    {
        pc.occupied_by_worker = Some(worker_id);
    }
    if let Some(w) = state.workers.get_mut(&worker_id) {
        w.state = WorkerStatus::Working;
        w.target_cell = Some(target_cell_id);
        w.assigned_cell = Some(position_cell_id);
    }

    ok()
}

/// Назначить на Deposit, автоматически выбрав первую свободную соседнюю позицию.
pub fn assign_worker(state: &mut EngineState, worker_id: WorkerId, cell_id: CellId) -> ApplyResult {
    if !state.workers.contains_key(&worker_id) {
        return err(EngineError::NotFound);
    }
    if state
        .workers
        .get(&worker_id)
        .is_some_and(|w| w.target_cell.is_some() || w.assigned_cell.is_some())
    {
        prepare_worker_for_reassignment(state, worker_id);
    }

    let (level, target_coord) = match state.cell_index.get(&cell_id).copied() {
        Some(v) => v,
        None => return err(EngineError::NotFound),
    };
    if !is_workable_deposit(state, level, target_coord) {
        return err(EngineError::InvalidCommand);
    }

    let reachable: HashSet<CellCoord> = state
        .reachable_cells
        .get(&level)
        .cloned()
        .unwrap_or_default();
    let mut found_adjacent = false;
    for &(dx, dy) in &NEIGHBOR_OFFSETS {
        let n = CellCoord::new(target_coord.0 + dx, target_coord.1 + dy);
        if !reachable.contains(&n) {
            continue;
        }
        found_adjacent = true;
        let Some(pos_cell) = cell_by_coord(state, level, n) else {
            continue;
        };
        if !is_passable(pos_cell.kind) || pos_cell.occupied_by_worker.is_some() {
            continue;
        }
        let placement_id = pos_cell.id;
        let result = assign_worker_to_target_cell(state, worker_id, cell_id, placement_id);
        if result.ok {
            return result;
        }
    }
    if !found_adjacent {
        return err(EngineError::Unreachable);
    }
    err(EngineError::CellOccupied)
}

pub fn assign_worker_to_deposit(
    state: &mut EngineState,
    worker_id: WorkerId,
    level_id: LevelId,
    target_cell_id: CellId,
) -> ApplyResult {
    if !state.workers.contains_key(&worker_id) {
        return err(EngineError::NotFound);
    }
    let on_level = state
        .cell_index
        .get(&target_cell_id)
        .is_some_and(|(lvl, _)| *lvl == level_id);
    if !on_level {
        return err(EngineError::InvalidCommand);
    }
    if let Some(result) =
        assign_from_current_placement_if_adjacent(state, worker_id, target_cell_id)
        && result.ok
    {
        return result;
    }
    if state
        .workers
        .get(&worker_id)
        .is_some_and(|w| w.target_cell.is_some() || w.assigned_cell.is_some())
    {
        let stopped = stop_worker(state, worker_id);
        if !stopped.ok {
            return stopped;
        }
    }
    assign_worker(state, worker_id, target_cell_id)
}

/// После выработки клетки — назначить соседний deposit, не двигая placement (Go mining.lua).
pub fn try_auto_continue(
    state: &mut EngineState,
    level: mining_shared::ids::LevelId,
    worker_id: WorkerId,
) {
    let Some(placement_id) = state.workers.get(&worker_id).and_then(|w| w.assigned_cell) else {
        return;
    };
    let Some((_, position_coord)) = state.cell_index.get(&placement_id).copied() else {
        return;
    };
    if state
        .workers
        .get(&worker_id)
        .is_some_and(|w| w.target_cell.is_some())
    {
        return;
    }
    seek_adjacent_deposit(state, level, worker_id, placement_id, position_coord);
}

/// Снять работника без штрафа (алиас `stop_worker` для working; для idle без placement — ошибка).
pub fn unassign_worker(state: &mut EngineState, worker_id: WorkerId) -> ApplyResult {
    let has_placement = state
        .workers
        .get(&worker_id)
        .is_some_and(|w| w.assigned_cell.is_some());
    if !has_placement {
        return err(if state.workers.contains_key(&worker_id) {
            EngineError::InvalidCommand
        } else {
            EngineError::NotFound
        });
    }
    stop_worker(state, worker_id)
}

fn ok() -> ApplyResult {
    ApplyResult {
        ok: true,
        error: None,
        remaining_ticks: 0,
        events: Vec::new(),
        data: None,
    }
}

fn err(e: EngineError) -> ApplyResult {
    ApplyResult {
        ok: false,
        error: Some(e),
        remaining_ticks: 0,
        events: Vec::new(),
        data: None,
    }
}

#[cfg(test)]
#[allow(clippy::needless_range_loop)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::{
        cell::{CellComponent, CellKind, ComponentKind},
        ids::{CellId, LevelId, WorkerId},
        types::{CellCoord, ChunkCoord, Money, Tick},
    };

    use crate::GameEngine;
    use crate::engine::GameEngineImpl;
    use crate::generation::chunk::{Chunk, local_of};
    use crate::state::{BalanceConfig, EngineState, LevelState, NewGameConfig, RulesConfig};
    use crate::workers::model::Worker;

    /// Same config as `mining_bevy_app::engine_resource::EngineResource::new()`,
    /// kept in sync deliberately so this test exercises exactly what the
    /// real game boots with.
    fn fresh_game_config() -> NewGameConfig {
        NewGameConfig {
            seed_phrase: "bevy".into(),
            base_level_size: 5,
            level_size_multiplier: NewGameConfig::MVP_LEVEL_SIZE_MULTIPLIER,
            max_level_size: 64,
            balance: BalanceConfig::default(),
            rules: RulesConfig::default(),
        }
    }

    fn test_rock(amount: u64) -> CellComponent {
        CellComponent {
            kind: ComponentKind::Rock,
            resource_id: None,
            initial_amount: amount,
            remaining_amount: amount,
            ratio: 1.0,
        }
    }

    fn set_deposit(ch: &mut Chunk, lx: usize, ly: usize) {
        let c = ch.cell_mut(lx, ly);
        c.kind = CellKind::Deposit;
        c.components = vec![test_rock(100)];
    }

    fn empty_state() -> EngineState {
        EngineState {
            seed_phrase: "test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            rules_config: RulesConfig::default(),
            highest_unlocked_worker_level: 1,
            money: Money::new(0),
            levels: HashMap::new(),
            chunks: HashMap::new(),
            cell_index: HashMap::new(),
            next_cell_id: 0,
            workers: HashMap::new(),
            next_worker_id: 0,
            storages: HashMap::new(),
            orders: HashMap::new(),
            unlocked_resources: HashSet::new(),
            reachable_cells: HashMap::new(),
            scouted_cells: HashMap::new(),
        }
    }

    fn build_state(reachable: &[CellCoord]) -> (EngineState, LevelId, CellId, CellId) {
        let mut state = empty_state();
        let lvl = LevelId::new(1);
        let chunk = Chunk::empty(lvl, ChunkCoord::new(0, 0), CellId::new(0));
        state.chunks.insert((lvl, ChunkCoord::new(0, 0)), chunk);
        for ly in 0..32 {
            for lx in 0..32 {
                let c = state
                    .chunks
                    .get(&(lvl, ChunkCoord::new(0, 0)))
                    .unwrap()
                    .cell(lx, ly);
                state.cell_index.insert(c.id, (lvl, c.coord));
            }
        }
        state.next_cell_id = 1024;

        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            set_deposit(ch, 1, 0);
        }

        state
            .reachable_cells
            .insert(lvl, reachable.iter().copied().collect());
        state.levels.insert(
            lvl,
            LevelState {
                id: lvl,
                depth: lvl.get(),
                size: 1,
                start_cell: CellCoord::new(0, 0),
                descent_cell: CellCoord::new(0, 0),
                is_current: true,
                stairs_reachable: false,
                next_level_id: None,
            },
        );
        (state, lvl, CellId::new(1), CellId::new(0))
    }

    #[test]
    fn assign_to_deposit_keeps_adjacent_placement() {
        let (mut state, lvl, target, placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            let (lx, ly) = local_of(CellCoord::new(0, 0));
            ch.cell_mut(lx, ly).occupied_by_worker = Some(wid);
        }
        {
            let w = state.workers.get_mut(&wid).unwrap();
            w.assigned_cell = Some(placement);
            w.target_cell = None;
        }

        let r = assign_worker_to_deposit(&mut state, wid, lvl, target);
        assert!(r.ok);
        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.assigned_cell, Some(placement));
        assert_eq!(w.target_cell, Some(target));
    }

    #[test]
    fn seek_adjacent_work_all_assigns_standing_worker() {
        let (mut state, lvl, target, placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            let (lx, ly) = local_of(CellCoord::new(0, 0));
            ch.cell_mut(lx, ly).occupied_by_worker = Some(wid);
        }
        {
            let w = state.workers.get_mut(&wid).unwrap();
            w.assigned_cell = Some(placement);
            w.target_cell = None;
        }

        seek_adjacent_work_all(&mut state, lvl);
        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.target_cell, Some(target));
    }

    #[test]
    fn assign_to_adjacent_deposit_succeeds() {
        let (mut state, _lvl, target, placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 2));

        let r = assign_worker(&mut state, wid, target);
        assert!(r.ok);

        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.state, WorkerStatus::Working);
        assert_eq!(w.target_cell, Some(target));
        assert_eq!(w.assigned_cell, Some(placement));

        let (lx, ly) = local_of(CellCoord::new(0, 0));
        let pc = state
            .chunks
            .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(lx, ly);
        assert_eq!(pc.occupied_by_worker, Some(wid));
    }

    #[test]
    fn assign_worker_to_target_cell_rejects_same_side() {
        let reachable = [
            CellCoord::new(9, 10),
            CellCoord::new(11, 10),
            CellCoord::new(10, 9),
            CellCoord::new(10, 11),
        ];
        let (mut state, lvl, _t, _p) = build_state(&reachable);
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            set_deposit(ch, 10, 10);
        }
        let target = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(10, 10)
            .id;
        let west = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(9, 10)
            .id;
        let east = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(11, 10)
            .id;

        let w1 = WorkerId::new(1);
        let w2 = WorkerId::new(2);
        state.workers.insert(w1, Worker::new(w1, 1));
        state.workers.insert(w2, Worker::new(w2, 1));
        assert!(assign_worker_to_target_cell(&mut state, w1, target, west).ok);
        let r = assign_worker_to_target_cell(&mut state, w2, target, west);
        assert_eq!(r.error, Some(EngineError::CellOccupied));
        assert!(assign_worker_to_target_cell(&mut state, w2, target, east).ok);
    }

    #[test]
    fn stop_worker_clears_assignment() {
        let (mut state, _lvl, target, _) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, wid, target);
        assert!(stop_worker(&mut state, wid).ok);
        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.state, WorkerStatus::Working);
        assert!(w.target_cell.is_none());
        assert!(w.assigned_cell.is_none());
    }

    #[test]
    fn assign_non_adjacent_deposit_unreachable() {
        let (mut state, _lvl, _target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        {
            let ch = state
                .chunks
                .get_mut(&(LevelId::new(1), ChunkCoord::new(0, 0)))
                .unwrap();
            ch.cell_mut(5, 0).kind = CellKind::Deposit;
            ch.cell_mut(5, 0).components = vec![test_rock(100)];
        }
        let target_far = state
            .chunks
            .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(5, 0)
            .id;
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));

        let r = assign_worker(&mut state, wid, target_far);
        assert_eq!(r.error, Some(EngineError::Unreachable));
    }

    #[test]
    fn assign_busy_worker_reassigned() {
        let (mut state, _lvl, target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        {
            let w = state.workers.get_mut(&wid).unwrap();
            w.state = WorkerStatus::Working;
            w.target_cell = Some(target);
        }
        let r = assign_worker(&mut state, wid, target);
        assert!(r.ok);
        assert_eq!(state.workers.get(&wid).unwrap().target_cell, Some(target));
    }

    /// Repro for the reported "worker stands right next to a deposit but
    /// mining never starts" bug: the very first worker a fresh game
    /// produces (bought via `BuyWorker`, exactly as `EngineResource::new()`
    /// plus one `BuyWorker` click would in `mining_bevy_app`) is used as-is,
    /// with no further placement/reassignment, then explicitly re-assigned
    /// to a Scouted deposit adjacent to the cell it already occupies via
    /// `AssignWorkerToDeposit`. Mining must actually progress afterwards.
    #[test]
    fn fresh_engine_initial_worker_assign_to_adjacent_deposit_mines() {
        let mut engine = GameEngineImpl::new(fresh_game_config());
        let level_id = LevelId::new(1);

        let buy = engine.apply(crate::commands::EngineCommand::BuyWorker);
        assert!(buy.ok, "BuyWorker failed: {buy:?}");

        let state = engine.export_state();
        let worker_id = *state.workers.keys().next().expect("worker #0 created");
        let worker = &state.workers[&worker_id];
        // Sanity: no assigned_cell/target_cell/occupied_by_worker desync for
        // the freshly-deployed worker — `deploy_worker` must always leave it
        // standing on a cell it actually occupies.
        let placement_id = worker
            .assigned_cell
            .expect("BuyWorker deploys the worker onto some cell");
        let (_, placement_coord) = state.cell_index[&placement_id];
        let placement_cell =
            cell_by_coord(&state, level_id, placement_coord).expect("placement cell exists");
        assert_eq!(
            placement_cell.occupied_by_worker,
            Some(worker_id),
            "worker.assigned_cell and cell.occupied_by_worker must be consistent"
        );
        assert_eq!(worker.state, WorkerStatus::Working);

        // Find a Scouted, workable deposit adjacent to the worker's current
        // cell (independent of whether `deploy_worker` already auto-assigned
        // it — we re-issue AssignWorkerToDeposit explicitly, exactly like a
        // player clicking the worker then clicking the deposit cell).
        let neighbor_offsets = [(0, -1), (0, 1), (-1, 0), (1, 0)];
        let target_coord = neighbor_offsets
            .iter()
            .map(|(dx, dy)| CellCoord::new(placement_coord.0 + dx, placement_coord.1 + dy))
            .find(|&c| is_workable_deposit(&state, level_id, c))
            .expect("a workable deposit adjacent to the initial worker's cell exists");
        let target_id = cell_by_coord(&state, level_id, target_coord)
            .expect("target cell exists")
            .id;

        let remaining_before: u64 = cell_by_coord(&state, level_id, target_coord)
            .unwrap()
            .components
            .iter()
            .map(|c| c.remaining_amount)
            .sum();

        let assign = engine.apply(crate::commands::EngineCommand::AssignWorkerToDeposit {
            worker_id,
            level_id,
            target_cell_id: target_id,
        });
        assert!(assign.ok, "AssignWorkerToDeposit failed: {assign:?}");

        for _ in 0..5 {
            let r = engine.apply(crate::commands::EngineCommand::Tick { ticks_passed: 1 });
            assert!(r.ok, "tick failed: {r:?}");
        }

        let state_after = engine.export_state();
        let remaining_after: u64 = cell_by_coord(&state_after, level_id, target_coord)
            .map(|c| c.components.iter().map(|comp| comp.remaining_amount).sum())
            .unwrap_or(0);
        assert!(
            remaining_after < remaining_before,
            "remaining_amount did not decrease: before={remaining_before} after={remaining_after}"
        );
    }

    /// Invariant guard: `cell.occupied_by_worker == Some(wid)` must always
    /// imply `state.workers[wid].assigned_cell == Some(that cell's id)`, for
    /// every generated chunk. This was investigated as a candidate root
    /// cause for "worker stands next to a deposit but can't be assigned"
    /// (a desync would make `assign_worker`'s neighbor scan reject a spot
    /// the target worker itself already stands on, since
    /// `pos_cell.occupied_by_worker.is_some()` doesn't special-case "self").
    ///
    /// It is *not* reachable through legitimate commands, though:
    /// - Every write site that sets `cell.occupied_by_worker = Some(id)`
    ///   (`assign_worker_to_target_cell`, `place_worker_and_seek_work` in
    ///   `workers/management.rs`) does so in the same function, with no
    ///   early return, immediately before/after setting that worker's
    ///   `assigned_cell` to the same cell id — both fields are written
    ///   atomically in single-threaded execution.
    /// - The only clearing site, `detach_worker`, clears the cell's
    ///   `occupied_by_worker` by resolving `worker.assigned_cell` through
    ///   `state.cell_index`; `cell_index` is append-only (grep shows no
    ///   `cell_index.remove` in production code) and every `assigned_cell`
    ///   value is always sourced from a real `cell_index` entry, so that
    ///   lookup can never fail for a legitimately-assigned worker.
    ///
    /// This test exercises a representative command sequence (buy, place,
    /// assign, stop, reassign, merge) through the real `GameEngineImpl` and
    /// checks the invariant holds throughout, as cheap regression coverage
    /// against future desyncs (e.g. if a future change adds an early return
    /// between the two writes).
    #[test]
    fn occupied_by_worker_stays_consistent_with_assigned_cell() {
        fn assert_invariant(engine: &GameEngineImpl) {
            let state = engine.export_state();
            for ((level, _chunk_coord), chunk) in &state.chunks {
                for cell in chunk.cells.iter().flatten() {
                    let Some(wid) = cell.occupied_by_worker else {
                        continue;
                    };
                    let worker = state
                        .workers
                        .get(&wid)
                        .unwrap_or_else(|| panic!("occupied_by_worker points at unknown {wid:?}"));
                    let assigned_coord = worker
                        .assigned_cell
                        .and_then(|id| state.cell_index.get(&id))
                        .map(|(lvl, coord)| (*lvl, *coord));
                    assert_eq!(
                        assigned_coord,
                        Some((*level, cell.coord)),
                        "cell {:?} on {level:?} is occupied_by_worker={wid:?}, but that \
                         worker's assigned_cell does not point back at it",
                        cell.coord
                    );
                }
            }
        }

        let mut engine = GameEngineImpl::new(fresh_game_config());
        let level_id = LevelId::new(1);
        assert_invariant(&engine);

        assert!(engine.apply(crate::commands::EngineCommand::BuyWorker).ok);
        assert_invariant(&engine);
        let w1 = *engine.export_state().workers.keys().next().unwrap();

        assert!(
            engine
                .apply(crate::commands::EngineCommand::StopWorker { worker_id: w1 })
                .ok
        );
        assert_invariant(&engine);

        // Re-place manually on an arbitrary reachable Empty cell, then
        // re-assign to an adjacent deposit — same sequence as the click-flow
        // regression test in `mining_bevy_app`.
        let state = engine.export_state();
        let placement_coord = state
            .reachable_cells
            .get(&level_id)
            .into_iter()
            .flatten()
            .copied()
            .find(|&c| {
                cell_by_coord(&state, level_id, c).is_some_and(|cell| cell.kind == CellKind::Empty)
            })
            .expect("a reachable Empty cell exists");
        let placement_id = cell_by_coord(&state, level_id, placement_coord).unwrap().id;
        assert!(
            engine
                .apply(crate::commands::EngineCommand::PlaceWorker {
                    worker_id: w1,
                    level_id,
                    cell_id: placement_id,
                })
                .ok
        );
        assert_invariant(&engine);

        assert!(engine.apply(crate::commands::EngineCommand::BuyWorker).ok);
        assert_invariant(&engine);
        let w2 = *engine
            .export_state()
            .workers
            .keys()
            .find(|id| **id != w1)
            .unwrap();

        // Merge always drops both source workers and creates a fresh one —
        // exercises detach/deploy/restore_assignment together.
        let merge = engine.apply(crate::commands::EngineCommand::MergeWorkers { a: w1, b: w2 });
        assert!(merge.ok, "merge failed: {merge:?}");
        assert_invariant(&engine);

        for _ in 0..5 {
            assert!(
                engine
                    .apply(crate::commands::EngineCommand::Tick { ticks_passed: 1 })
                    .ok
            );
            assert_invariant(&engine);
        }
    }

    #[test]
    fn max_four_workers_per_cell() {
        let reachable = [
            CellCoord::new(9, 10),
            CellCoord::new(11, 10),
            CellCoord::new(10, 9),
            CellCoord::new(10, 11),
        ];
        let (mut state, lvl, _default_target, _placement) = build_state(&reachable);
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            set_deposit(ch, 10, 10);
        }
        let target = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(10, 10)
            .id;
        for i in 1..=5u32 {
            let wid = WorkerId::new(i);
            state.workers.insert(wid, Worker::new(wid, 1));
        }
        for i in 1..=4u32 {
            assert!(assign_worker(&mut state, WorkerId::new(i), target).ok);
        }
        let r = assign_worker(&mut state, WorkerId::new(5), target);
        assert_eq!(r.error, Some(EngineError::CellOccupied));
    }

    #[test]
    fn unassign_frees_placement_keeps_progress() {
        let (mut state, _lvl, target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, wid, target);

        {
            let ch = state
                .chunks
                .get_mut(&(LevelId::new(1), ChunkCoord::new(0, 0)))
                .unwrap();
            ch.cell_mut(1, 0).progress = 42;
        }

        assert!(unassign_worker(&mut state, wid).ok);
        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.state, WorkerStatus::Working);
        assert!(w.assigned_cell.is_none());

        let (plx, ply) = local_of(CellCoord::new(0, 0));
        assert_eq!(
            state
                .chunks
                .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
                .unwrap()
                .cell(plx, ply)
                .occupied_by_worker,
            None
        );
        let (tlx, tly) = local_of(CellCoord::new(1, 0));
        assert_eq!(
            state
                .chunks
                .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
                .unwrap()
                .cell(tlx, tly)
                .progress,
            42
        );
    }

    #[test]
    fn assign_non_deposit_rejected() {
        let (mut state, _lvl, _target, placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        let r = assign_worker(&mut state, wid, placement);
        assert_eq!(r.error, Some(EngineError::InvalidCommand));
    }

    #[test]
    fn assign_unknown_worker_not_found() {
        let (mut state, _lvl, target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let r = assign_worker(&mut state, WorkerId::new(999), target);
        assert_eq!(r.error, Some(EngineError::NotFound));
    }

    #[test]
    fn assign_unknown_cell_not_found() {
        let (mut state, _lvl, _target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        let r = assign_worker(&mut state, wid, CellId::new(999_999));
        assert_eq!(r.error, Some(EngineError::NotFound));
    }

    #[test]
    fn unassign_unknown_worker_not_found() {
        let (mut state, _lvl, _target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let r = unassign_worker(&mut state, WorkerId::new(999));
        assert_eq!(r.error, Some(EngineError::NotFound));
    }

    #[test]
    fn unassign_idle_worker_invalid() {
        let (mut state, _lvl, _target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        let r = unassign_worker(&mut state, wid);
        assert_eq!(r.error, Some(EngineError::InvalidCommand));
    }

    #[test]
    fn assign_cross_chunk_placement() {
        let (mut state, lvl, _target, _placement) = build_state(&[CellCoord::new(32, 0)]);
        let chunk1 = Chunk::empty(lvl, ChunkCoord::new(1, 0), CellId::new(1024));
        state.chunks.insert((lvl, ChunkCoord::new(1, 0)), chunk1);
        for ly in 0..32 {
            for lx in 0..32 {
                let c = state
                    .chunks
                    .get(&(lvl, ChunkCoord::new(1, 0)))
                    .unwrap()
                    .cell(lx, ly);
                state.cell_index.insert(c.id, (lvl, c.coord));
            }
        }
        state.next_cell_id = 2048;
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            set_deposit(ch, 31, 0);
        }
        let target = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(31, 0)
            .id;
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));

        assert!(assign_worker(&mut state, wid, target).ok);
        let placement_expected = state
            .chunks
            .get(&(lvl, ChunkCoord::new(1, 0)))
            .unwrap()
            .cell(0, 0)
            .id;
        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.assigned_cell, Some(placement_expected));
    }
}
