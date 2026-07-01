//! T4.3 — назначение и снятие работников с клетки.
//!
//! Источник: SYSTEM.md §9, docs/game-design.md:81-84, TASKS.md T4.3.
//!
//! По спеке (SYSTEM.md §9) игрок выбирает соседнюю закрытую (`Deposit`)
//! клетку для разработки; работник при этом занимает одну из соседних
//! открытых достижимых (`Empty` + reachable) клеток (placement). Максимум 4
//! работника на одну closed-клетку — по одному с каждой стороны; одна
//! открытая клетка занята только одним работником. Скорость разработки =
//! сумма скоростей назначенных работников (используется в T4.4).
//!
//! Поэтому `AssignWorker { worker_id, cell_id }` передаёт целевую `Deposit`,
//! а `Worker` хранит ОБА: `target_cell` (Deposit) и `assigned_cell`
//! (placement, источник истины для `CellState.occupied_by_worker`).
//!
//! ponytail: проверка «max 4» — линейный обход `state.workers` (O(workers))
//! без дополнительного индекса; upgrade — счётчик по target, если работников
//! станет много.

use mining_shared::{
    cell::CellKind,
    errors::EngineError,
    ids::{CellId, LevelId, WorkerId},
    types::CellCoord,
};

use crate::commands::ApplyResult;
use crate::generation::chunk::{chunk_of, local_of};
use crate::state::{EngineState, GamePhase, NewGameConfig};
use crate::workers::model::WorkerStatus;

/// Максимум работников на одну closed-клетку (SYSTEM.md §9: «по одному с
/// каждой стороны» = 4).
const MAX_WORKERS_PER_CELL: usize = 4;

/// Смещения соседей клетки (4-связность). Порядок фиксирован для
/// детерминированного выбора placement.
const NEIGHBOR_OFFSETS: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// Назначить свободного работника `worker_id` на разработку Deposit-клетки
/// `cell_id`. Работник встаёт на одну из соседних достижимых пустых клеток
/// (placement); целевая клетка запоминается в `Worker.target_cell`.
pub fn assign_worker(
    state: &mut EngineState,
    config: &NewGameConfig,
    worker_id: WorkerId,
    cell_id: CellId,
) -> ApplyResult {
    // Фазовый гейт: в ShiftRunning — только если разрешено конфигом.
    if state.phase == GamePhase::ShiftRunning && !config.allow_worker_reassignment_during_shift {
        return err(EngineError::InvalidPhase);
    }

    // Работник существует и свободен.
    let worker = match state.workers.get(&worker_id) {
        Some(w) => w,
        None => return err(EngineError::NotFound),
    };
    if worker.state != WorkerStatus::Idle
        || worker.assigned_cell.is_some()
        || worker.target_cell.is_some()
    {
        return err(EngineError::WorkerBusy);
    }

    // Целевая клетка существует и является Deposit.
    let (level, target_coord) = match state.cell_index.get(&cell_id) {
        Some(v) => *v,
        None => return err(EngineError::NotFound),
    };
    let target = match cell_by_coord(state, level, target_coord) {
        Some(c) => c,
        None => return err(EngineError::NotFound),
    };
    if target.kind != CellKind::Deposit {
        return err(EngineError::InvalidCommand);
    }

    // Смежность с reachable + выбор placement среди соседних достижимых Empty.
    let reachable = state.reachable_cells.get(&level);
    let mut adjacent_reachable = false;
    let mut placement_coord: Option<CellCoord> = None;
    for &(dx, dy) in &NEIGHBOR_OFFSETS {
        let n = CellCoord::new(target_coord.0 + dx, target_coord.1 + dy);
        let is_reachable = reachable.is_some_and(|s| s.contains(&n));
        if !is_reachable {
            continue;
        }
        adjacent_reachable = true;
        if placement_coord.is_none()
            && let Some(c) = cell_by_coord(state, level, n)
            && c.kind == CellKind::Empty
            && c.occupied_by_worker.is_none()
        {
            placement_coord = Some(n);
        }
    }
    if !adjacent_reachable {
        return err(EngineError::Unreachable);
    }

    // Max 4 работника на одну closed-клетку (проверяем до выбора placement,
    // иначе 5-й при занятых соседях дал бы CellOccupied вместо InvalidCommand).
    let count = state
        .workers
        .values()
        .filter(|w| w.target_cell == Some(cell_id))
        .count();
    if count >= MAX_WORKERS_PER_CELL {
        return err(EngineError::InvalidCommand);
    }

    let placement_coord = match placement_coord {
        Some(c) => c,
        None => return err(EngineError::CellOccupied),
    };

    // Применяем: placement_id + занятость placement, состояние работника.
    let placement_id = cell_by_coord(state, level, placement_coord)
        .map(|c| c.id)
        .expect("placement_coord валиден из цикла выше");
    if let Some(pc) = cell_by_coord_mut(state, level, placement_coord) {
        pc.occupied_by_worker = Some(worker_id);
    }
    if let Some(w) = state.workers.get_mut(&worker_id) {
        w.state = WorkerStatus::Working;
        w.target_cell = Some(cell_id);
        w.assigned_cell = Some(placement_id);
    }

    ok()
}

/// Снять работника `worker_id` без штрафа. Прогресс разработки Deposit
/// сохраняется (CELL.progress не трогается); освобождается placement.
pub fn unassign_worker(
    state: &mut EngineState,
    config: &NewGameConfig,
    worker_id: WorkerId,
) -> ApplyResult {
    // Фазовый гейт — тот же, что и для назначения.
    if state.phase == GamePhase::ShiftRunning && !config.allow_worker_reassignment_during_shift {
        return err(EngineError::InvalidPhase);
    }

    let worker = match state.workers.get(&worker_id) {
        Some(w) => w,
        None => return err(EngineError::NotFound),
    };
    let placement_id = match worker.assigned_cell {
        Some(id) => id,
        None => return err(EngineError::InvalidCommand),
    };

    // Освободить placement. Прогресс Deposit НЕ трогаем — сохраняется.
    if let Some((level, placement_coord)) = state.cell_index.get(&placement_id).copied()
        && let Some(pc) = cell_by_coord_mut(state, level, placement_coord)
    {
        pc.occupied_by_worker = None;
    }
    if let Some(w) = state.workers.get_mut(&worker_id) {
        w.assigned_cell = None;
        w.target_cell = None;
        w.state = WorkerStatus::Idle;
    }

    ok()
}

/// Клетка по координате на уровне (через чанк), иммутабельно.
fn cell_by_coord(
    state: &EngineState,
    level: LevelId,
    coord: CellCoord,
) -> Option<&crate::state::CellState> {
    let (lx, ly) = local_of(coord);
    state
        .chunks
        .get(&(level, chunk_of(coord)))
        .map(|ch| ch.cell(lx, ly))
}

/// Клетка по координате на уровне, мутабельно.
fn cell_by_coord_mut(
    state: &mut EngineState,
    level: LevelId,
    coord: CellCoord,
) -> Option<&mut crate::state::CellState> {
    let (lx, ly) = local_of(coord);
    state
        .chunks
        .get_mut(&(level, chunk_of(coord)))
        .map(|ch| ch.cell_mut(lx, ly))
}

fn ok() -> ApplyResult {
    ApplyResult {
        ok: true,
        error: None,
        remaining_ticks: 0,
        events: Vec::new(),
    }
}

fn err(e: EngineError) -> ApplyResult {
    ApplyResult {
        ok: false,
        error: Some(e),
        remaining_ticks: 0,
        events: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::{
        ids::{CellId, LevelId, WorkerId},
        types::{CellCoord, ChunkCoord, Money, Tick},
    };

    use crate::generation::chunk::Chunk;
    use crate::state::{EngineState, GamePhase, LevelState};
    use crate::workers::model::Worker;

    fn empty_state() -> EngineState {
        EngineState {
            seed_phrase: "test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            phase: GamePhase::ShiftPlanning,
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
        // Чанк (0,0): все клетки Empty, id = ly*32 + lx.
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

        // Целевая Deposit-клетка (1,0) → id=1; placement (0,0) → id=0.
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            ch.cell_mut(1, 0).kind = CellKind::Deposit;
        }

        state
            .reachable_cells
            .insert(lvl, reachable.iter().copied().collect());
        state.levels.insert(
            lvl,
            LevelState {
                id: lvl,
                size: 1,
                start_cell: CellCoord::new(0, 0),
                descent_cell: CellCoord::new(0, 0),
                is_current: true,
            },
        );
        (state, lvl, CellId::new(1), CellId::new(0))
    }

    fn allow_cfg() -> NewGameConfig {
        NewGameConfig {
            seed_phrase: "test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 10,
            allow_worker_reassignment_during_shift: true,
        }
    }

    fn deny_cfg() -> NewGameConfig {
        let mut c = allow_cfg();
        c.allow_worker_reassignment_during_shift = false;
        c
    }

    #[test]
    fn assign_to_adjacent_deposit_succeeds() {
        let (mut state, _lvl, target, placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 2));

        let r = assign_worker(&mut state, &allow_cfg(), wid, target);
        assert!(r.ok);
        assert_eq!(r.error, None);

        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.state, WorkerStatus::Working);
        assert_eq!(w.target_cell, Some(target));
        assert_eq!(w.assigned_cell, Some(placement));

        // Placement (0,0) занят работником.
        let (lx, ly) = local_of(CellCoord::new(0, 0));
        let pc = state
            .chunks
            .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(lx, ly);
        assert_eq!(pc.occupied_by_worker, Some(wid));
    }

    #[test]
    fn assign_non_adjacent_deposit_unreachable() {
        // reachable только (0,0); target (5,0) не имеет достижимых соседей.
        let (mut state, _lvl, _target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        {
            let ch = state
                .chunks
                .get_mut(&(LevelId::new(1), ChunkCoord::new(0, 0)))
                .unwrap();
            ch.cell_mut(5, 0).kind = CellKind::Deposit;
        }
        let target_far = state
            .chunks
            .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(5, 0)
            .id;
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));

        let r = assign_worker(&mut state, &allow_cfg(), wid, target_far);
        assert!(!r.ok);
        assert_eq!(r.error, Some(EngineError::Unreachable));
        assert!(state.workers.get(&wid).unwrap().target_cell.is_none());
    }

    #[test]
    fn assign_busy_worker_rejected() {
        let (mut state, _lvl, target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        // Займём его вручную.
        {
            let w = state.workers.get_mut(&wid).unwrap();
            w.state = WorkerStatus::Working;
            w.target_cell = Some(target);
        }
        let r = assign_worker(&mut state, &allow_cfg(), wid, target);
        assert_eq!(r.error, Some(EngineError::WorkerBusy));
    }

    #[test]
    fn max_four_workers_per_cell() {
        // 4 достижимых Empty-соседа вокруг target (10,10) — все в чанке (0,0).
        let reachable = [
            CellCoord::new(9, 10),
            CellCoord::new(11, 10),
            CellCoord::new(10, 9),
            CellCoord::new(10, 11),
        ];
        let (mut state, lvl, _default_target, _placement) = build_state(&reachable);
        // Deposit-цель в (10,10) → id = ly*32 + lx = 330.
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            ch.cell_mut(10, 10).kind = CellKind::Deposit;
        }
        let target = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(10, 10)
            .id;
        // 5 работников.
        for i in 1..=5u32 {
            let wid = WorkerId::new(i);
            state.workers.insert(wid, Worker::new(wid, 1));
        }
        // Первые 4 назначаются успешно.
        for i in 1..=4u32 {
            let r = assign_worker(&mut state, &allow_cfg(), WorkerId::new(i), target);
            assert!(r.ok, "worker {i} should be assigned");
        }
        // 5-й — превышение лимита max 4.
        let r = assign_worker(&mut state, &allow_cfg(), WorkerId::new(5), target);
        assert!(!r.ok);
        assert_eq!(r.error, Some(EngineError::InvalidCommand));
        assert!(
            state
                .workers
                .get(&WorkerId::new(5))
                .unwrap()
                .target_cell
                .is_none()
        );
    }

    #[test]
    fn unassign_frees_placement_keeps_progress() {
        let (mut state, _lvl, target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, &allow_cfg(), wid, target);

        // Прогресс Deposit (имитация T4.4).
        {
            let ch = state
                .chunks
                .get_mut(&(LevelId::new(1), ChunkCoord::new(0, 0)))
                .unwrap();
            ch.cell_mut(1, 0).progress = 42;
        }

        let r = unassign_worker(&mut state, &allow_cfg(), wid);
        assert!(r.ok);

        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.state, WorkerStatus::Idle);
        assert!(w.assigned_cell.is_none());
        assert!(w.target_cell.is_none());

        // Placement свободен, прогресс Deposit сохранён.
        let (plx, ply) = local_of(CellCoord::new(0, 0));
        let pc = state
            .chunks
            .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(plx, ply);
        assert_eq!(pc.occupied_by_worker, None);
        let (tlx, tly) = local_of(CellCoord::new(1, 0));
        let tc = state
            .chunks
            .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(tlx, tly);
        assert_eq!(tc.progress, 42);
    }

    #[test]
    fn phase_gate_blocks_during_shift_when_disallowed() {
        // 2 placement-клетки под двух работников.
        let (mut state, _lvl, target, _placement) =
            build_state(&[CellCoord::new(0, 0), CellCoord::new(2, 0)]);
        state.phase = GamePhase::ShiftRunning;
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));

        // Запрещено в ShiftRunning.
        let r = assign_worker(&mut state, &deny_cfg(), wid, target);
        assert_eq!(r.error, Some(EngineError::InvalidPhase));

        // Разрешено флагом.
        let r = assign_worker(&mut state, &allow_cfg(), wid, target);
        assert!(r.ok);

        // ShiftPlanning — всегда разрешено (даже при deny-флаге).
        let wid2 = WorkerId::new(2);
        state.workers.insert(wid2, Worker::new(wid2, 1));
        state.phase = GamePhase::ShiftPlanning;
        let r = assign_worker(&mut state, &deny_cfg(), wid2, target);
        assert!(r.ok);
    }

    // ---- Error-ветки assign (review T4.3: покрытие заявлено, но не тестировано) ---

    #[test]
    fn assign_non_deposit_rejected() {
        // (0,0) — Empty (не Deposit); assign на неё → InvalidCommand.
        let (mut state, _lvl, _target, placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        let r = assign_worker(&mut state, &allow_cfg(), wid, placement);
        assert_eq!(r.error, Some(EngineError::InvalidCommand));
    }

    #[test]
    fn assign_unknown_worker_not_found() {
        let (mut state, _lvl, target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let r = assign_worker(&mut state, &allow_cfg(), WorkerId::new(999), target);
        assert_eq!(r.error, Some(EngineError::NotFound));
    }

    #[test]
    fn assign_unknown_cell_not_found() {
        let (mut state, _lvl, _target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        let r = assign_worker(&mut state, &allow_cfg(), wid, CellId::new(999_999));
        assert_eq!(r.error, Some(EngineError::NotFound));
    }

    // ---- Error-ветки unassign ---------------------------------------------------

    #[test]
    fn unassign_unknown_worker_not_found() {
        let (mut state, _lvl, _target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let r = unassign_worker(&mut state, &allow_cfg(), WorkerId::new(999));
        assert_eq!(r.error, Some(EngineError::NotFound));
    }

    #[test]
    fn unassign_idle_worker_invalid() {
        let (mut state, _lvl, _target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1)); // свободен
        let r = unassign_worker(&mut state, &allow_cfg(), wid);
        assert_eq!(r.error, Some(EngineError::InvalidCommand));
    }

    #[test]
    fn unassign_phase_gate_during_shift_when_disallowed() {
        // Назначаем в ShiftPlanning, затем ShiftRunning+deny → unassign запрещён.
        let (mut state, _lvl, target, _placement) = build_state(&[CellCoord::new(0, 0)]);
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, &allow_cfg(), wid, target);

        state.phase = GamePhase::ShiftRunning;
        let r = unassign_worker(&mut state, &deny_cfg(), wid);
        assert_eq!(r.error, Some(EngineError::InvalidPhase));
        // Назначение не снято.
        assert_eq!(state.workers.get(&wid).unwrap().target_cell, Some(target));
    }

    // ---- Cross-chunk placement (граница чанка) ----------------------------------

    #[test]
    fn assign_cross_chunk_placement() {
        // target (31,0) в чанке (0,0); placement (32,0) в чанке (1,0).
        let (mut state, lvl, _target, _placement) = build_state(&[CellCoord::new(32, 0)]);
        // Догенерируем чанк (1,0), id от 1024.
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
        // Deposit-цель в (31,0).
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            ch.cell_mut(31, 0).kind = CellKind::Deposit;
        }
        let target = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(31, 0)
            .id;
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));

        let r = assign_worker(&mut state, &allow_cfg(), wid, target);
        assert!(r.ok);

        // Placement = (32,0) в чанке (1,0).
        let placement_expected = state
            .chunks
            .get(&(lvl, ChunkCoord::new(1, 0)))
            .unwrap()
            .cell(0, 0)
            .id;
        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.target_cell, Some(target));
        assert_eq!(w.assigned_cell, Some(placement_expected));

        let (plx, ply) = local_of(CellCoord::new(32, 0));
        assert_eq!(
            state
                .chunks
                .get(&(lvl, ChunkCoord::new(1, 0)))
                .unwrap()
                .cell(plx, ply)
                .occupied_by_worker,
            Some(wid)
        );
    }
}
