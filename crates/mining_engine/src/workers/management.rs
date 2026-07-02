//! T4.5 — покупка и объединение работников.
//!
//! Источник: SYSTEM.md §8 (185-199), docs/game-design.md:67-79,
//! REQUIREMENTS.md:17,19, docs/engine-api.md:77-78,222-224.

use mining_shared::{errors::EngineError, ids::WorkerId, types::Money};

use crate::commands::ApplyResult;
use crate::state::{EngineState, GamePhase};
use crate::workers::model::{Worker, WorkerStatus};

/// Ponytail: цена работника. Вынести в BalanceConfig (T10.2).
const BASE_WORKER_PRICE_CENTS: i64 = 1000; // $10

/// Стоимость покупки работника уровня `buy_level`.
/// Ponytail: монотонно растёт, 2^(level-1) * base (согласовано со speed).
fn worker_price(buy_level: u32) -> i64 {
    let shift = buy_level.saturating_sub(1).min(63);
    // ponytail: saturating против overflow при аномальном buy_level; формула — BalanceConfig T10.2
    BASE_WORKER_PRICE_CENTS
        .checked_shl(shift)
        .unwrap_or(i64::MAX)
}

/// Купить работника за деньги. Уровень = `max(1, highestUnlocked - 2)`,
/// где highestUnlocked — максимальный уровень среди `state.workers`.
/// Разрешена только в `ShiftPlanning`.
pub fn buy_worker(state: &mut EngineState) -> ApplyResult {
    if state.phase != GamePhase::ShiftPlanning {
        return err(EngineError::InvalidPhase);
    }
    let highest = state.workers.values().map(|w| w.level).max().unwrap_or(0);
    let buy_level = if highest <= 2 { 1u32 } else { highest - 2 };
    let cost = worker_price(buy_level);
    if state.money.get() < cost {
        // ponytail: InsufficientFunds — T10.2.
        return err(EngineError::InvalidCommand);
    }
    let id = WorkerId::new(state.next_worker_id);
    state.workers.insert(id, Worker::new(id, buy_level));
    state.next_worker_id += 1;
    state.money = Money::new(state.money.get() - cost);
    ok()
}

/// Объединить 2 свободных работников одного уровня в 1 следующего.
/// Бесплатно. Разрешена только в `ShiftPlanning`.
pub fn merge_workers(state: &mut EngineState, a: WorkerId, b: WorkerId) -> ApplyResult {
    if state.phase != GamePhase::ShiftPlanning {
        return err(EngineError::InvalidPhase);
    }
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
    let idle = |w: &Worker| {
        w.state == WorkerStatus::Idle && w.assigned_cell.is_none() && w.target_cell.is_none()
    };
    if !idle(&wa) || !idle(&wb) {
        return err(EngineError::WorkerBusy);
    }
    if wa.level != wb.level {
        return err(EngineError::InvalidCommand);
    }
    let new_level = wa.level + 1;
    state.workers.remove(&a);
    state.workers.remove(&b);
    let id = WorkerId::new(state.next_worker_id);
    state.workers.insert(id, Worker::new(id, new_level));
    state.next_worker_id += 1;
    ok()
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

    use mining_shared::types::Tick;

    use crate::state::EngineState;

    /// Минимальный EngineState для management-тестов
    /// (workers + money + next_worker_id + phase).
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

    // ---- BuyWorker -------------------------------------------------------------

    #[test]
    fn buy_empty_pool_creates_level1_and_charges() {
        let mut state = empty_state();
        state.money = Money::new(100_000);
        state.next_worker_id = 5;

        let r = buy_worker(&mut state);
        assert!(r.ok);
        assert_eq!(r.error, None);

        let id = WorkerId::new(5);
        let w = state.workers.get(&id).expect("worker inserted");
        assert_eq!(w.level, 1);
        assert_eq!(w.state, WorkerStatus::Idle);
        assert!(w.assigned_cell.is_none());
        assert!(w.target_cell.is_none());
        // cost = 1000 << 0 = 1000.
        assert_eq!(state.money, Money::new(100_000 - 1000));
        assert_eq!(state.next_worker_id, 6);
    }

    #[test]
    fn buy_unlock_rule() {
        fn buy_level_for_highest(highest: u32) -> u32 {
            let mut state = empty_state();
            state.money = Money::new(i64::MAX / 2);
            let wid = WorkerId::new(1);
            state.workers.insert(wid, Worker::new(wid, highest));
            state.next_worker_id = 100;
            buy_worker(&mut state);
            let new_id = WorkerId::new(100);
            state.workers.get(&new_id).unwrap().level
        }

        assert_eq!(buy_level_for_highest(3), 1);
        assert_eq!(buy_level_for_highest(4), 2);
        assert_eq!(buy_level_for_highest(5), 3);
        // Низкий/пустой пул → 1.
        let mut state = empty_state();
        state.money = Money::new(i64::MAX / 2);
        buy_worker(&mut state);
        assert_eq!(state.workers.get(&WorkerId::new(0)).unwrap().level, 1);
    }

    #[test]
    fn buy_insufficient_money_rejected() {
        let mut state = empty_state();
        state.money = Money::new(500); // < 1000.
        state.next_worker_id = 3;
        let workers_before = state.workers.clone();
        let money_before = state.money;
        let nwid_before = state.next_worker_id;

        let r = buy_worker(&mut state);
        assert!(!r.ok);
        assert_eq!(r.error, Some(EngineError::InvalidCommand));
        assert_eq!(state.workers, workers_before);
        assert_eq!(state.money, money_before);
        assert_eq!(state.next_worker_id, nwid_before);
    }

    #[test]
    fn buy_blocked_in_shift_running() {
        let mut state = empty_state();
        state.phase = GamePhase::ShiftRunning;
        state.money = Money::new(100_000);

        let r = buy_worker(&mut state);
        assert_eq!(r.error, Some(EngineError::InvalidPhase));
        assert!(state.workers.is_empty());
    }

    // ---- MergeWorkers ----------------------------------------------------------

    #[test]
    fn merge_two_idle_same_level() {
        let mut state = empty_state();
        let a = WorkerId::new(1);
        let b = WorkerId::new(2);
        state.workers.insert(a, Worker::new(a, 2));
        state.workers.insert(b, Worker::new(b, 2));
        state.next_worker_id = 10;

        let r = merge_workers(&mut state, a, b);
        assert!(r.ok);
        assert_eq!(r.error, None);

        assert!(!state.workers.contains_key(&a));
        assert!(!state.workers.contains_key(&b));
        let new_id = WorkerId::new(10);
        let w = state.workers.get(&new_id).expect("merged worker");
        assert_eq!(w.level, 3);
        assert_eq!(w.state, WorkerStatus::Idle);
        assert_eq!(state.next_worker_id, 11);
        assert_eq!(state.workers.len(), 1);
    }

    #[test]
    fn merge_busy_rejected() {
        let mut state = empty_state();
        let a = WorkerId::new(1);
        let b = WorkerId::new(2);
        let mut wa = Worker::new(a, 1);
        wa.state = WorkerStatus::Working;
        state.workers.insert(a, wa);
        state.workers.insert(b, Worker::new(b, 1));
        let before = state.workers.clone();

        let r = merge_workers(&mut state, a, b);
        assert_eq!(r.error, Some(EngineError::WorkerBusy));
        assert_eq!(state.workers, before);

        // Занятость через assigned_cell также блокирует.
        let mut state2 = empty_state();
        let a2 = WorkerId::new(1);
        let b2 = WorkerId::new(2);
        let mut wa2 = Worker::new(a2, 1);
        wa2.assigned_cell = Some(mining_shared::ids::CellId::new(7));
        state2.workers.insert(a2, wa2);
        state2.workers.insert(b2, Worker::new(b2, 1));
        let before2 = state2.workers.clone();
        let r2 = merge_workers(&mut state2, a2, b2);
        assert_eq!(r2.error, Some(EngineError::WorkerBusy));
        assert_eq!(state2.workers, before2);
    }

    #[test]
    fn merge_different_levels_rejected() {
        let mut state = empty_state();
        let a = WorkerId::new(1);
        let b = WorkerId::new(2);
        state.workers.insert(a, Worker::new(a, 1));
        state.workers.insert(b, Worker::new(b, 2));
        let before = state.workers.clone();

        let r = merge_workers(&mut state, a, b);
        assert_eq!(r.error, Some(EngineError::InvalidCommand));
        assert_eq!(state.workers, before);
    }

    #[test]
    fn merge_same_id_rejected() {
        let mut state = empty_state();
        let a = WorkerId::new(1);
        state.workers.insert(a, Worker::new(a, 1));

        let r = merge_workers(&mut state, a, a);
        assert_eq!(r.error, Some(EngineError::InvalidCommand));
        assert_eq!(state.workers.len(), 1);
    }

    #[test]
    fn merge_unknown_id_not_found() {
        let mut state = empty_state();
        let a = WorkerId::new(1);
        state.workers.insert(a, Worker::new(a, 1));
        let before = state.workers.clone();

        let r = merge_workers(&mut state, a, WorkerId::new(999));
        assert_eq!(r.error, Some(EngineError::NotFound));
        assert_eq!(state.workers, before);

        // Оба неизвестны.
        let r2 = merge_workers(&mut state, WorkerId::new(998), WorkerId::new(999));
        assert_eq!(r2.error, Some(EngineError::NotFound));
    }

    #[test]
    fn merge_blocked_in_shift_running() {
        let mut state = empty_state();
        state.phase = GamePhase::ShiftRunning;
        let a = WorkerId::new(1);
        let b = WorkerId::new(2);
        state.workers.insert(a, Worker::new(a, 1));
        state.workers.insert(b, Worker::new(b, 1));

        let r = merge_workers(&mut state, a, b);
        assert_eq!(r.error, Some(EngineError::InvalidPhase));
        assert_eq!(state.workers.len(), 2);
    }
}
