//! Непрерывный игровой тик (parity с ai-mines-go/lua/simulation/tick.lua).

use mining_shared::types::Tick;

use crate::{
    commands::ApplyResult,
    generation::lazy::ensure_coverage,
    simulation::{mining, orders, reachability, visibility},
    state::EngineState,
    workers::assignment::seek_adjacent_work_all,
};

/// Продвинуть время на `ticks_passed` тиков без границ смен.
pub fn advance(state: &mut EngineState, ticks_passed: u64) -> ApplyResult {
    if ticks_passed == 0 {
        return ok();
    }

    for _ in 0..ticks_passed {
        state.tick = Tick::new(state.tick.get().saturating_add(1));

        let level_ids: Vec<_> = state.levels.keys().copied().collect();
        for level_id in level_ids {
            if mining::process_tick(state, level_id) {
                reachability::refresh_reachable(state, level_id);
                visibility::refresh_scouted(state, level_id);
                ensure_coverage(state, level_id);
            }
            seek_adjacent_work_all(state, level_id);
        }

        orders::settle(state);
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

#[cfg(test)]
mod tests {
    use crate::GameEngine;
    use crate::engine::GameEngineImpl;
    use mining_shared::types::{Money, Tick};

    use crate::state::{BalanceConfig, NewGameConfig, RulesConfig};

    fn cfg() -> NewGameConfig {
        NewGameConfig {
            seed_phrase: "tick-test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 10,
            balance: BalanceConfig::default(),
            rules: RulesConfig::default(),
        }
    }

    #[test]
    fn tick_advances_without_phase_gating() {
        let mut engine = GameEngineImpl::new(cfg());
        let before = engine.export_state().tick;
        let result = engine.apply(crate::commands::EngineCommand::Tick { ticks_passed: 5 });
        assert!(result.ok);
        assert_eq!(engine.export_state().tick, Tick::new(before.get() + 5));
        assert_eq!(result.remaining_ticks, 0);
    }

    #[test]
    fn buy_worker_allowed_anytime() {
        let mut engine = GameEngineImpl::new(cfg());
        let mut state = engine.export_state();
        state.money = Money::new(10_000);
        engine = GameEngineImpl::from_state(state, cfg());
        assert!(engine.apply(crate::commands::EngineCommand::BuyWorker).ok);
    }
}
