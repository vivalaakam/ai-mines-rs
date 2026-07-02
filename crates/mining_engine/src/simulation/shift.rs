use mining_shared::errors::EngineError;

use crate::{
    commands::{ApplyResult, EngineEvent, ShiftCompletedReason},
    simulation::{mining, orders},
    state::{BalanceConfig, EngineState, GamePhase},
};

pub fn shift_ticks() -> u64 {
    BalanceConfig::default().shift_ticks
}

pub fn tick(state: &mut EngineState, ticks_passed: u64) -> ApplyResult {
    if state.phase != GamePhase::ShiftRunning {
        return err(EngineError::InvalidPhase);
    }
    let shift_ticks = shift_ticks();
    let elapsed = state.tick.get() % shift_ticks;
    let remaining = shift_ticks - elapsed;
    let to_process = ticks_passed.min(remaining);
    if to_process > 0 {
        mining::run_mining_ticks(state, to_process);
    }
    orders::expire_orders(state);
    if to_process == remaining {
        finish_shift(state, ticks_passed.saturating_sub(to_process))
    } else {
        ok(0, Vec::new())
    }
}

pub fn fast_forward_to_shift_end(state: &mut EngineState) -> ApplyResult {
    if state.phase != GamePhase::ShiftRunning {
        return err(EngineError::InvalidPhase);
    }
    let shift_ticks = shift_ticks();
    let elapsed = state.tick.get() % shift_ticks;
    tick(state, shift_ticks - elapsed)
}

pub fn start_next_shift(state: &mut EngineState) -> ApplyResult {
    if state.phase != GamePhase::ShiftPlanning {
        return err(EngineError::InvalidPhase);
    }
    state.phase = GamePhase::ShiftRunning;
    orders::ensure_available_order(state);
    ok(0, Vec::new())
}

fn finish_shift(state: &mut EngineState, remaining_ticks: u64) -> ApplyResult {
    orders::distribute_to_active_orders(state);
    orders::ensure_available_order(state);
    state.phase = GamePhase::ShiftPlanning;
    ok(
        remaining_ticks,
        vec![EngineEvent::AutosaveRequested {
            reason: ShiftCompletedReason::ShiftCompleted,
        }],
    )
}

fn ok(remaining_ticks: u64, events: Vec<EngineEvent>) -> ApplyResult {
    ApplyResult {
        ok: true,
        error: None,
        remaining_ticks,
        events,
    }
}

fn err(error: EngineError) -> ApplyResult {
    ApplyResult {
        ok: false,
        error: Some(error),
        remaining_ticks: 0,
        events: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::types::{Money, Tick};

    fn state() -> EngineState {
        EngineState {
            seed_phrase: "test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            phase: GamePhase::ShiftRunning,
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

    #[test]
    fn tick_stops_at_shift_boundary() {
        let mut state = state();
        let result = tick(&mut state, 301);
        assert!(result.ok);
        assert_eq!(state.tick, Tick::new(300));
        assert_eq!(state.phase, GamePhase::ShiftPlanning);
        assert_eq!(result.remaining_ticks, 1);
    }

    #[test]
    fn start_next_shift_only_from_planning() {
        let mut state = state();
        assert_eq!(
            start_next_shift(&mut state).error,
            Some(EngineError::InvalidPhase)
        );
        state.phase = GamePhase::ShiftPlanning;
        assert!(start_next_shift(&mut state).ok);
        assert_eq!(state.phase, GamePhase::ShiftRunning);
    }

    #[test]
    fn autosave_event_after_shift() {
        let mut state = state();
        let result = fast_forward_to_shift_end(&mut state);
        assert_eq!(
            result.events,
            vec![EngineEvent::AutosaveRequested {
                reason: ShiftCompletedReason::ShiftCompleted
            }]
        );
    }
}
