//! T4.4 — tick-based mining: добыча компонентов пропорционально ratio,
//! storage-full приостановка, переход Deposit → Empty.
//!
//! Источник: SYSTEM.md §7:165-169, §9:201-211, REQUIREMENTS.md:43-51,75,
//! docs/game-design.md:63-66,230-234, TASKS.md T4.4.
//!
//! ## Модель прогресса
//! Источник истины добычи — `CellComponent.remaining_amount` (модель B,
//! docs/persistence.md:111-114 допускает избыточность progress/work_target).
//! `CellState.progress` ведётся как производный кэш для UI (`+= total_speed`
//! за тик); completion определяется по `all remaining_amount == 0`, а НЕ по
//! `progress >= work_target`. `work_target` не устанавливается в T4.4 (UI — T10.2).
//!
//! ## Алгоритм тика
//! 1. Группируем Working-работников по `target_cell`.
//! 2. Для каждой Deposit-цели: `total_speed = sum(worker_speed)`.
//! 3. Доступные компоненты = порода (всегда) + ресурсы с `free_capacity > 0`,
//!    у которых `remaining_amount > 0`.
//! 4. Если доступных нет → все назначенные работники → `BlockedByStorage`
//!    (REQUIREMENTS.md:51). Иначе возвращаем `BlockedByStorage → Working`.
//! 5. `mined_i = round(total_speed * ratio_i / total_ratio)`, ограниченный
//!    `remaining_amount_i` и (для ресурса) `free_capacity(rid)`.
//! 6. `remaining_amount_i -= mined_i`; ресурс → на склад, порода исчезает.
//! 7. Если все `remaining_amount == 0` → `kind = Empty`, работники свободны,
//!    placement освобождён, `refresh_reachable` + `ensure_coverage`.
//!
//! ponytail: `f32` ratio с `round()` без компенсации накопления (погрешность
//! ≤1/компонент за тик — баланс-уточняемо в T10.2); O(workers + компонентов)
//! per tick; полный пересчёт BFS после открытия клетки.

use std::collections::HashMap;

use mining_shared::{
    cell::{CellKind, ComponentKind},
    ids::{CellId, WorkerId},
};

use crate::generation::lazy::ensure_coverage;
use crate::simulation::reachability::refresh_reachable;
use crate::simulation::storage;
use crate::state::EngineState;
use crate::state::cell_access::{cell_by_coord, cell_by_coord_mut};
use crate::workers::assignment::try_auto_continue;
use crate::workers::model::{WorkerStatus, worker_speed};

/// Обработать один тик добычи по уровню `level_id`. Возвращает true, если была активность.
pub fn process_tick(state: &mut EngineState, level_id: mining_shared::ids::LevelId) -> bool {
    let mut groups: HashMap<CellId, (Vec<WorkerId>, u64)> = HashMap::new();
    for w in state.workers.values() {
        if (w.state == WorkerStatus::Working || w.state == WorkerStatus::BlockedByStorage)
            && let Some(target) = w.target_cell
            && state
                .cell_index
                .get(&target)
                .is_some_and(|(lvl, _)| *lvl == level_id)
        {
            let entry = groups.entry(target).or_default();
            entry.0.push(w.id);
            entry.1 = entry.1.saturating_add(worker_speed(w.level));
        }
    }
    if groups.is_empty() {
        return false;
    }
    for (target_id, (worker_ids, total_speed)) in groups {
        mine_cell_tick(state, target_id, &worker_ids, total_speed);
    }
    true
}

/// Обработать `ticks_passed` тиков добычи (legacy helper для unit-тестов).
pub fn run_mining_ticks(state: &mut EngineState, ticks_passed: u64) {
    for _ in 0..ticks_passed {
        for level_id in state.levels.keys().copied().collect::<Vec<_>>() {
            process_tick(state, level_id);
        }
    }
}

/// Один тик добычи: группировка Working-работников по target-клетке и выработка.
#[allow(dead_code)]
fn mine_one_tick(state: &mut EngineState) {
    for level_id in state.levels.keys().copied().collect::<Vec<_>>() {
        process_tick(state, level_id);
    }
}

/// Выработка одной Deposit-клетки за тик назначенными работниками.
fn mine_cell_tick(
    state: &mut EngineState,
    target_id: CellId,
    worker_ids: &[WorkerId],
    total_speed: u64,
) {
    let Some((level, coord)) = state.cell_index.get(&target_id).copied() else {
        return;
    };
    // Snapshot компонентов + проверка, что клетка ещё Deposit.
    let (kind, comps): (CellKind, Vec<mining_shared::cell::CellComponent>) =
        match cell_by_coord(state, level, coord) {
            Some(c) => (c.kind, c.components.clone()),
            None => return,
        };
    if kind != CellKind::Deposit || comps.is_empty() {
        return;
    }

    // Доступные компоненты: порода всегда; ресурс — при free_capacity > 0.
    let mut available: Vec<usize> = Vec::new();
    for (i, comp) in comps.iter().enumerate() {
        if comp.remaining_amount == 0 {
            continue;
        }
        match comp.kind {
            ComponentKind::Rock => available.push(i),
            ComponentKind::Resource => {
                if let Some(rid) = comp.resource_id
                    && storage::free_capacity(state, rid) > 0
                {
                    available.push(i);
                }
            }
        }
    }

    if available.is_empty() {
        // Все оставшиеся компоненты заблокированы складом → простой.
        for wid in worker_ids {
            if let Some(w) = state.workers.get_mut(wid)
                && w.state == WorkerStatus::Working
            {
                w.state = WorkerStatus::BlockedByStorage;
            }
        }
        return;
    }
    // Место появилось — вернуть работника из простоя.
    for wid in worker_ids {
        if let Some(w) = state.workers.get_mut(wid)
            && w.state == WorkerStatus::BlockedByStorage
        {
            w.state = WorkerStatus::Working;
        }
    }

    // Доля каждого доступного компонента (пропорционально ratio).
    let total_ratio: f32 = available.iter().map(|&i| comps[i].ratio).sum();
    let mut mined = vec![0u64; comps.len()];
    for &i in &available {
        let share = if total_ratio > 0.0 {
            (total_speed as f32 * comps[i].ratio / total_ratio).round() as u64
        } else {
            // ponytail: ratio не задан — поровну между доступными.
            total_speed / available.len() as u64
        };
        let cap = match comps[i].kind {
            ComponentKind::Resource => comps[i]
                .resource_id
                .map_or(0, |rid| storage::free_capacity(state, rid)),
            ComponentKind::Rock => u64::MAX,
        };
        mined[i] = share.min(comps[i].remaining_amount).min(cap);
    }

    // Применить к клетке: remaining_amount, progress, возможный Deposit → Empty.
    let mut became_empty = false;
    if let Some(cell) = cell_by_coord_mut(state, level, coord) {
        for (i, comp) in cell.components.iter_mut().enumerate() {
            comp.remaining_amount = comp.remaining_amount.saturating_sub(mined[i]);
        }
        cell.progress = cell.progress.saturating_add(total_speed);
        if cell.components.iter().all(|c| c.remaining_amount == 0) {
            cell.kind = CellKind::Empty;
            became_empty = true;
        }
    }

    // Ресурс → на склад (порода просто исчезла).
    for &i in &available {
        if comps[i].kind == ComponentKind::Resource
            && let Some(rid) = comps[i].resource_id
        {
            storage::add_to_storage(state, rid, mined[i]);
        }
    }

    // Completion: освободить target, сохранить placement, auto-continue.
    if became_empty {
        let worker_ids: Vec<WorkerId> = worker_ids.to_vec();
        for wid in &worker_ids {
            if let Some(w) = state.workers.get_mut(wid) {
                w.target_cell = None;
                w.state = WorkerStatus::Working;
            }
        }
        refresh_reachable(state, level);
        for wid in &worker_ids {
            try_auto_continue(state, level, *wid);
        }
        ensure_coverage(state, level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::{
        cell::{CellComponent, CellKind, ComponentKind},
        ids::{CellId, LevelId, ResourceId, StorageId, WorkerId},
        types::{CellCoord, ChunkCoord, Money, Tick},
    };

    use crate::RulesConfig;
    use crate::generation::chunk::{Chunk, local_of};
    use crate::state::{EngineState, LevelState, StorageState};
    use crate::workers::assignment::assign_worker;
    use crate::workers::model::Worker;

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

    /// Построить состояние: чанк (0,0), Deposit-цель в `target_coord` с
    /// компонентами `comps`, reachable-клетки, склады.
    fn build(
        reachable: &[CellCoord],
        target_coord: CellCoord,
        comps: Vec<CellComponent>,
        storages: Vec<StorageState>,
    ) -> (EngineState, LevelId, CellId) {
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
        let (tlx, tly) = local_of(target_coord);
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            let c = ch.cell_mut(tlx, tly);
            c.kind = CellKind::Deposit;
            c.components = comps;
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
        for s in storages {
            state.storages.insert(s.id, s);
        }
        let target_id = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(tlx, tly)
            .id;
        (state, lvl, target_id)
    }

    fn rock(amount: u64) -> CellComponent {
        CellComponent {
            kind: ComponentKind::Rock,
            resource_id: None,
            initial_amount: amount,
            remaining_amount: amount,
            ratio: 1.0,
        }
    }

    fn resource(rid: u32, amount: u64, ratio: f32) -> CellComponent {
        CellComponent {
            kind: ComponentKind::Resource,
            resource_id: Some(ResourceId::new(rid)),
            initial_amount: amount,
            remaining_amount: amount,
            ratio,
        }
    }

    fn storage(id: u32, rid: u32, capacity: u64, stored: u64) -> StorageState {
        StorageState {
            id: StorageId::new(id),
            resource_id: ResourceId::new(rid),
            upgrade_level: 1,
            capacity,
            stored_amount: stored,
        }
    }

    fn cell_kind(state: &EngineState, lvl: LevelId, coord: CellCoord) -> CellKind {
        let (lx, ly) = local_of(coord);
        state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(lx, ly)
            .kind
    }

    fn cell_comps(state: &EngineState, lvl: LevelId, coord: CellCoord) -> Vec<CellComponent> {
        let (lx, ly) = local_of(coord);
        state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(lx, ly)
            .components
            .clone()
    }

    #[test]
    fn rock_only_completion_becomes_empty() {
        // Deposit (1,0): порода remaining=3. Работник L1 (speed=1) → 3 тика.
        let (mut state, lvl, target) = build(
            &[CellCoord::new(0, 0)],
            CellCoord::new(1, 0),
            vec![rock(3)],
            vec![],
        );
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assert!(assign_worker(&mut state, wid, target).ok);

        run_mining_ticks(&mut state, 3);

        // Клетка выработана → Empty, работник свободен, placement свободен.
        assert_eq!(
            cell_kind(&state, lvl, CellCoord::new(1, 0)),
            CellKind::Empty
        );
        assert_eq!(
            cell_comps(&state, lvl, CellCoord::new(1, 0))[0].remaining_amount,
            0
        );
        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.state, WorkerStatus::Working);
        assert!(w.target_cell.is_none());
        // Placement сохраняется (Go: worker стоит на клетке после выработки).
        assert_eq!(w.assigned_cell, Some(CellId::new(0)));
        let (plx, ply) = local_of(CellCoord::new(0, 0));
        assert_eq!(
            state
                .chunks
                .get(&(lvl, ChunkCoord::new(0, 0)))
                .unwrap()
                .cell(plx, ply)
                .occupied_by_worker,
            Some(wid)
        );
        // reachable расширен: (1,0) теперь достижима.
        assert!(
            state
                .reachable_cells
                .get(&lvl)
                .unwrap()
                .contains(&CellCoord::new(1, 0))
        );
    }

    #[test]
    fn multi_worker_speed_sums() {
        // 2 работника L1 (speed 1+1=2) на породу remaining=5 → 1 тик = 2 добыто.
        let (mut state, _lvl, target) = build(
            &[CellCoord::new(0, 0), CellCoord::new(2, 0)],
            CellCoord::new(1, 0),
            vec![rock(5)],
            vec![],
        );
        for i in 1..=2u32 {
            let wid = WorkerId::new(i);
            state.workers.insert(wid, Worker::new(wid, 1));
            assert!(assign_worker(&mut state, wid, target).ok);
        }
        run_mining_ticks(&mut state, 1);
        assert_eq!(
            cell_comps(&state, _lvl, CellCoord::new(1, 0))[0].remaining_amount,
            3
        );
    }

    #[test]
    fn resource_goes_to_storage() {
        // Stone remaining=3, склад cap=10 stored=0. 3 тика → весь ресурс на склад.
        let (mut state, lvl, target) = build(
            &[CellCoord::new(0, 0)],
            CellCoord::new(1, 0),
            vec![resource(1, 3, 1.0)],
            vec![storage(1, 1, 10, 0)],
        );
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, wid, target);

        run_mining_ticks(&mut state, 3);

        assert_eq!(
            cell_kind(&state, lvl, CellCoord::new(1, 0)),
            CellKind::Empty
        );
        assert_eq!(
            state
                .storages
                .get(&StorageId::new(1))
                .unwrap()
                .stored_amount,
            3
        );
    }

    #[test]
    fn storage_full_blocks_resource_and_blocks_worker() {
        // Только ресурс, склад полон → ресурсов нет в available → BlockedByStorage.
        let (mut state, _lvl, target) = build(
            &[CellCoord::new(0, 0)],
            CellCoord::new(1, 0),
            vec![resource(1, 5, 1.0)],
            vec![storage(1, 1, 2, 2)], // cap=2, stored=2 → full
        );
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, wid, target);

        run_mining_ticks(&mut state, 2);

        assert_eq!(
            state.workers.get(&wid).unwrap().state,
            WorkerStatus::BlockedByStorage
        );
        // Ресурс не добыт.
        assert_eq!(
            cell_comps(&state, _lvl, CellCoord::new(1, 0))[0].remaining_amount,
            5
        );
        assert_eq!(
            state
                .storages
                .get(&StorageId::new(1))
                .unwrap()
                .stored_amount,
            2
        );
    }

    #[test]
    fn mixed_rock_resource_with_full_storage_miners_rock_only() {
        // Deposit с породой + ресурсом, склад ресурса полон (free_capacity=0).
        // Порода всегда доступна → worker остаётся Working, рок mined, ресурс нет.
        let (mut state, _lvl, target) = build(
            &[CellCoord::new(0, 0)],
            CellCoord::new(1, 0),
            vec![rock(10), resource(1, 10, 1.0)],
            vec![storage(1, 1, 2, 2)], // cap=2, stored=2 → full
        );
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, wid, target);

        run_mining_ticks(&mut state, 1);

        // Worker не блокирован — порода доступна.
        assert_eq!(
            state.workers.get(&wid).unwrap().state,
            WorkerStatus::Working
        );
        let comps = cell_comps(&state, _lvl, CellCoord::new(1, 0));
        // Рок уменьшился (speed=1, ratio 1.0/(1.0+1.0)=0.5 → round=1).
        assert_eq!(comps[0].remaining_amount, 9);
        // Ресурс не добыт — склад полон.
        assert_eq!(comps[1].remaining_amount, 10);
        assert_eq!(
            state
                .storages
                .get(&StorageId::new(1))
                .unwrap()
                .stored_amount,
            2
        );
    }

    #[test]
    fn blocked_worker_resumes_when_storage_freed() {
        let (mut state, _lvl, target) = build(
            &[CellCoord::new(0, 0)],
            CellCoord::new(1, 0),
            vec![resource(1, 5, 1.0)],
            vec![storage(1, 1, 2, 2)],
        );
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, wid, target);

        run_mining_ticks(&mut state, 1);
        assert_eq!(
            state.workers.get(&wid).unwrap().state,
            WorkerStatus::BlockedByStorage
        );

        // Расширяем склад → место появилось.
        state.storages.get_mut(&StorageId::new(1)).unwrap().capacity = 10;
        run_mining_ticks(&mut state, 1);
        assert_eq!(
            state.workers.get(&wid).unwrap().state,
            WorkerStatus::Working
        );
        // 1 единица добыта (free_capacity было 8, mined=1).
        assert_eq!(
            cell_comps(&state, _lvl, CellCoord::new(1, 0))[0].remaining_amount,
            4
        );
    }

    #[test]
    fn auto_continue_mines_adjacent_deposit() {
        // (0,0) worker mines (1,0); (0,1) — соседний deposit → auto-continue.
        let (mut state, lvl, first_target) = build(
            &[CellCoord::new(0, 0)],
            CellCoord::new(1, 0),
            vec![rock(1)],
            vec![],
        );
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            ch.cell_mut(0, 1).kind = CellKind::Deposit;
            ch.cell_mut(0, 1).components = vec![rock(5)];
        }
        let second_target = state
            .chunks
            .get(&(lvl, ChunkCoord::new(0, 0)))
            .unwrap()
            .cell(0, 1)
            .id;
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 1));
        assign_worker(&mut state, wid, first_target);
        run_mining_ticks(&mut state, 1);

        let w = state.workers.get(&wid).unwrap();
        assert_eq!(w.state, WorkerStatus::Working);
        assert_eq!(w.target_cell, Some(second_target));
        assert_eq!(w.assigned_cell, Some(CellId::new(0)));
    }

    #[test]
    fn proportional_mining_by_ratio() {
        // Порода 60% + Stone 40%, total_speed=16 (один tick с большим speed).
        // Используем 1 работника L5 (speed=16) → проверим пропорцию через
        // ratio на 1 тике: rock mined≈10, stone≈6.
        let (mut state, _lvl, target) = build(
            &[CellCoord::new(0, 0)],
            CellCoord::new(1, 0),
            vec![rock_with(100, 0.6), resource(1, 100, 0.4)],
            vec![storage(1, 1, 1000, 0)],
        );
        // L5 → speed = 5. ratio 0.6/0.4 → rock round(3)=3, stone round(2)=2.
        let wid = WorkerId::new(1);
        state.workers.insert(wid, Worker::new(wid, 5));
        assign_worker(&mut state, wid, target);

        run_mining_ticks(&mut state, 1);
        let comps = cell_comps(&state, _lvl, CellCoord::new(1, 0));
        assert_eq!(comps[0].remaining_amount, 97);
        assert_eq!(comps[1].remaining_amount, 98);
        assert_eq!(
            state
                .storages
                .get(&StorageId::new(1))
                .unwrap()
                .stored_amount,
            2
        );
    }

    fn rock_with(amount: u64, ratio: f32) -> CellComponent {
        CellComponent {
            kind: ComponentKind::Rock,
            resource_id: None,
            initial_amount: amount,
            remaining_amount: amount,
            ratio,
        }
    }
}
