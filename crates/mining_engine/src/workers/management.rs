//! T4.5 — покупка и объединение работников.

use std::collections::{HashSet, VecDeque};

use mining_shared::{
    cell::CellKind,
    errors::EngineError,
    ids::{CellId, LevelId, WorkerId},
    types::{CellCoord, Money},
};

use crate::commands::ApplyResult;
use crate::state::cell_access::{cell_by_coord, cell_by_coord_mut};
use crate::state::{BalanceConfig, EngineState};
use crate::workers::assignment::{
    assign_worker_to_target_cell, detach_worker, restore_assignment, snapshot_assignment,
    stop_worker, try_auto_continue,
};
use crate::workers::model::{Worker, WorkerStatus};

const NEIGHBOR_OFFSETS: [(i32, i32); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];

fn is_passable(kind: CellKind) -> bool {
    matches!(kind, CellKind::Empty | CellKind::StairsArea)
}

fn is_workable_deposit(state: &EngineState, level: LevelId, coord: CellCoord) -> bool {
    let Some(cell) = cell_by_coord(state, level, coord) else {
        return false;
    };
    cell.kind == CellKind::Deposit && cell.components.iter().any(|c| c.remaining_amount > 0)
}

/// Поставить работника на клетку и сразу искать соседний deposit (Go `place_idle_worker` + seek).
pub fn place_worker_and_seek_work(
    state: &mut EngineState,
    worker_id: WorkerId,
    level_id: LevelId,
    position_coord: CellCoord,
) {
    detach_worker(state, worker_id);
    let Some(cell) = cell_by_coord(state, level_id, position_coord) else {
        return;
    };
    if cell.occupied_by_worker.is_some_and(|id| id != worker_id) {
        return;
    }
    let position_id = cell.id;
    if let Some(pc) = cell_by_coord_mut(state, level_id, position_coord) {
        pc.occupied_by_worker = Some(worker_id);
    }
    if let Some(w) = state.workers.get_mut(&worker_id) {
        w.assigned_cell = Some(position_id);
        w.target_cell = None;
        w.state = WorkerStatus::Working;
    }
    for &(dx, dy) in &NEIGHBOR_OFFSETS {
        let neighbor = CellCoord::new(position_coord.0 + dx, position_coord.1 + dy);
        if !is_workable_deposit(state, level_id, neighbor) {
            continue;
        }
        let Some(target_id) = cell_by_coord(state, level_id, neighbor).map(|c| c.id) else {
            continue;
        };
        if assign_worker_to_target_cell(state, worker_id, target_id, position_id).ok {
            return;
        }
    }
    try_auto_continue(state, level_id, worker_id);
}

/// Разместить нового работника на карте (Go `deploy_worker`).
pub fn deploy_worker(state: &mut EngineState, worker_id: WorkerId, level_id: LevelId) {
    let Some(start) = state.levels.get(&level_id).map(|l| l.start_cell) else {
        return;
    };
    if !state.workers.contains_key(&worker_id) {
        return;
    }

    let mut visited = HashSet::new();
    let mut queue = VecDeque::from([start]);
    visited.insert(start);

    while let Some(pos) = queue.pop_front() {
        let Some(cell) = cell_by_coord(state, level_id, pos) else {
            continue;
        };
        if !is_passable(cell.kind) {
            continue;
        };
        let reachable = state
            .reachable_cells
            .get(&level_id)
            .is_some_and(|s| s.contains(&pos));
        if !reachable {
            continue;
        }

        if cell.occupied_by_worker.is_none() {
            let position_id = cell.id;
            for &(dx, dy) in &NEIGHBOR_OFFSETS {
                let neighbor = CellCoord::new(pos.0 + dx, pos.1 + dy);
                if !is_workable_deposit(state, level_id, neighbor) {
                    continue;
                }
                let Some(target_id) = cell_by_coord(state, level_id, neighbor).map(|c| c.id) else {
                    continue;
                };
                if assign_worker_to_target_cell(state, worker_id, target_id, position_id).ok {
                    return;
                }
            }
        }

        for &(dx, dy) in &NEIGHBOR_OFFSETS {
            let next = CellCoord::new(pos.0 + dx, pos.1 + dy);
            if visited.insert(next) {
                queue.push_back(next);
            }
        }
    }

    place_worker_and_seek_work(state, worker_id, level_id, start);
}

/// Переместить работника на проходимую клетку без назначения на добычу.
pub fn move_worker_to_cell(
    state: &mut EngineState,
    worker_id: WorkerId,
    level_id: LevelId,
    cell_id: CellId,
) -> ApplyResult {
    if !state.workers.contains_key(&worker_id) {
        return err(EngineError::NotFound);
    }
    let Some((lvl, coord)) = state.cell_index.get(&cell_id).copied() else {
        return err(EngineError::NotFound);
    };
    if lvl != level_id {
        return err(EngineError::InvalidCommand);
    }
    let Some(cell) = cell_by_coord(state, level_id, coord) else {
        return err(EngineError::NotFound);
    };
    if !is_passable(cell.kind) {
        return err(EngineError::InvalidCommand);
    }
    if cell.occupied_by_worker.is_some_and(|id| id != worker_id) {
        return err(EngineError::CellOccupied);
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
    place_worker_and_seek_work(state, worker_id, level_id, coord);
    ok()
}

fn worker_price(buy_level: u32) -> i64 {
    let level = buy_level as i64;
    BalanceConfig::default()
        .base_worker_price_cents
        .saturating_mul(level)
        .saturating_mul(level)
}

pub fn buy_worker(state: &mut EngineState) -> ApplyResult {
    let highest = state
        .workers
        .values()
        .map(|w| w.level)
        .max()
        .unwrap_or(state.highest_unlocked_worker_level);
    let buy_level = if highest <= 2 { 1u32 } else { highest - 2 };
    let cost = worker_price(buy_level);
    if state.money.get() < cost {
        return err(EngineError::InvalidCommand);
    }
    let id = WorkerId::new(state.next_worker_id);
    state.workers.insert(id, Worker::new(id, buy_level));
    state.next_worker_id += 1;
    state.money = Money::new(state.money.get() - cost);
    if buy_level > state.highest_unlocked_worker_level {
        state.highest_unlocked_worker_level = buy_level;
    }
    if let Some((level_id, _)) = state.levels.iter().find(|(_, l)| l.is_current) {
        deploy_worker(state, id, *level_id);
    }
    ok()
}

pub fn merge_workers(state: &mut EngineState, a: WorkerId, b: WorkerId) -> ApplyResult {
    if a == b {
        return err(EngineError::InvalidCommand);
    }
    let wa = match state.workers.get(&a) {
        Some(w) => w.clone(),
        None => return err(EngineError::NotFound),
    };
    let wb = match state.workers.get(&b) {
        Some(w) => w.clone(),
        None => return err(EngineError::NotFound),
    };
    if wa.level != wb.level {
        return err(EngineError::InvalidCommand);
    }

    let target_placement = snapshot_assignment(state, b);
    for id in [a, b] {
        if let Some(snap) = snapshot_assignment(state, id)
            && (snap.target_cell.is_some() || snap.position_cell.is_some())
        {
            let stopped = stop_worker(state, id);
            if !stopped.ok {
                return stopped;
            }
        }
    }

    detach_worker(state, a);
    detach_worker(state, b);
    let new_level = wa.level + 1;
    state.workers.remove(&a);
    state.workers.remove(&b);
    let id = WorkerId::new(state.next_worker_id);
    state.workers.insert(id, Worker::new(id, new_level));
    state.next_worker_id += 1;
    if new_level > state.highest_unlocked_worker_level {
        state.highest_unlocked_worker_level = new_level;
    }

    if let Some(snap) = target_placement {
        restore_assignment(state, id, snap);
    } else if let Some((level_id, _)) = state.levels.iter().find(|(_, l)| l.is_current) {
        deploy_worker(state, id, *level_id);
    }
    if state
        .workers
        .get(&id)
        .is_some_and(|w| w.assigned_cell.is_none() && w.target_cell.is_none())
        && let Some((level_id, _)) = state.levels.iter().find(|(_, l)| l.is_current)
    {
        deploy_worker(state, id, *level_id);
    }
    ok()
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
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::types::Tick;

    use crate::state::RulesConfig;

    fn empty_state() -> EngineState {
        EngineState {
            seed_phrase: "test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            money: Money::new(0),
            rules_config: RulesConfig::default(),
            highest_unlocked_worker_level: 1,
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

    #[test]
    fn buy_worker_cost_is_level_squared_times_base() {
        let mut state = empty_state();
        state.money = Money::new(10_000);
        assert!(buy_worker(&mut state).ok);
        assert_eq!(state.money, Money::new(9950));
    }

    #[test]
    fn buy_insufficient_money_rejected() {
        let mut state = empty_state();
        state.money = Money::new(10);
        let workers_before = state.workers.clone();
        let r = buy_worker(&mut state);
        assert!(!r.ok);
        assert_eq!(state.workers, workers_before);
    }

    #[test]
    fn merge_same_level_workers() {
        let mut state = empty_state();
        let a = WorkerId::new(1);
        let b = WorkerId::new(2);
        state.workers.insert(a, Worker::new(a, 2));
        state.workers.insert(b, Worker::new(b, 2));
        state.next_worker_id = 10;
        assert!(merge_workers(&mut state, a, b).ok);
        let new_id = WorkerId::new(10);
        assert_eq!(state.workers.get(&new_id).unwrap().level, 3);
    }
}
