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

    use crate::generation::chunk::{Chunk, local_of};
    use crate::state::{EngineState, LevelState, RulesConfig};
    use crate::workers::model::Worker;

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
