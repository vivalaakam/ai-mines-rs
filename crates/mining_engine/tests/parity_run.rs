//! Integration tests ported from `ai-mines-go/tests/run.lua` (Phase 3).

use mining_engine::{
    EngineCommand, EngineQuery, GameEngine, GameEngineImpl, NewGameConfig, ReadResult, RulesConfig,
    Viewport, state::BalanceConfig,
};

use mining_shared::{
    cell::{CellKind, CellVisibility},
    errors::EngineError,
    ids::LevelId,
};

fn cfg(seed: &str) -> NewGameConfig {
    NewGameConfig {
        seed_phrase: seed.into(),
        base_level_size: 5,
        level_size_multiplier: 1.10,
        max_level_size: 10,
        balance: BalanceConfig::default(),
        rules: RulesConfig::default(),
    }
}

fn clear_deposits_for_descend(engine: &mut GameEngineImpl, seed: &str) {
    use mining_engine::simulation::reachability::refresh_reachable;
    let lvl = LevelId::new(1);
    let mut state = engine.export_state();
    for ((lid, _), ch) in state.chunks.iter_mut() {
        if *lid != lvl {
            continue;
        }
        for row in &mut ch.cells {
            for cell in row {
                if cell.kind == CellKind::Deposit {
                    cell.kind = CellKind::Empty;
                    cell.components.clear();
                }
            }
        }
    }
    refresh_reachable(&mut state, lvl);
    *engine = GameEngineImpl::from_state(state, cfg(seed));
}

#[test]
fn tick_advances_game_time_by_ticks_passed() {
    let mut eng = GameEngineImpl::new(cfg("tick-advance-seed"));
    let ReadResult::GameTime(before) = eng.read(EngineQuery::GetGameTime) else {
        panic!("expected GameTime");
    };
    let r = eng.apply(EngineCommand::Tick { ticks_passed: 5 });
    assert!(r.ok);
    let ReadResult::GameTime(after) = eng.read(EngineQuery::GetGameTime) else {
        panic!("expected GameTime");
    };
    assert_eq!(after.tick.get(), before.tick.get() + 5);
}

#[test]
fn create_next_level_rejected_until_stairs_reachable() {
    let mut eng = GameEngineImpl::new(cfg("next-level-seed"));
    let r = eng.apply(EngineCommand::CreateNextLevel {
        from_level_id: LevelId::new(1),
    });
    assert!(!r.ok);
    assert_eq!(r.error, Some(EngineError::StairsNotReachable));
}

#[test]
fn create_next_level_succeeds_when_stairs_reachable() {
    let mut eng = GameEngineImpl::new(cfg("next-level-ok-seed"));
    clear_deposits_for_descend(&mut eng, "next-level-ok-seed");
    let r = eng.apply(EngineCommand::CreateNextLevel {
        from_level_id: LevelId::new(1),
    });
    assert!(r.ok, "create_next_level failed: {r:?}");
    assert!(eng.export_state().levels.contains_key(&LevelId::new(2)));
}

#[test]
fn available_orders_at_game_start() {
    let eng = GameEngineImpl::new(cfg("orders-seed"));
    let ReadResult::AvailableOrders(snapshot) = eng.read(EngineQuery::GetAvailableOrders) else {
        panic!("expected AvailableOrders");
    };
    assert!(!snapshot.orders.is_empty());
}

#[test]
fn get_level_view_returns_scouted_and_unknown_cells() {
    let eng = GameEngineImpl::new(cfg("level-view-seed"));
    let ReadResult::LevelView(view) = eng.read(EngineQuery::GetLevelView {
        level_id: LevelId::new(1),
        viewport: Viewport {
            x: 0,
            y: 0,
            width: 32,
            height: 32,
        },
    }) else {
        panic!("expected LevelView");
    };
    assert!(
        view.cells
            .iter()
            .any(|c| c.visibility == CellVisibility::Scouted)
    );
    assert!(
        view.cells
            .iter()
            .any(|c| c.visibility == CellVisibility::Unknown)
    );
}

#[test]
fn buy_worker_deploys_onto_map() {
    let mut eng = GameEngineImpl::new(cfg("auto-deploy-seed"));
    let before = eng.export_state().workers.len();
    let r = eng.apply(EngineCommand::BuyWorker);
    assert!(r.ok, "buy_worker failed: {r:?}");
    let ReadResult::Workers(snapshot) = eng.read(EngineQuery::GetWorkers) else {
        panic!("expected Workers");
    };
    assert_eq!(snapshot.workers.len(), before + 1);
    let worker = snapshot.workers.last().expect("new worker");
    assert!(
        worker.assigned_cell.is_some(),
        "deployed worker needs placement"
    );
}

#[test]
fn decline_order_empties_available_pool() {
    let mut eng = GameEngineImpl::new(cfg("orders-decline-seed"));
    let ReadResult::AvailableOrders(before) = eng.read(EngineQuery::GetAvailableOrders) else {
        panic!("expected orders");
    };
    for order in &before.orders {
        let r = eng.apply(EngineCommand::DeclineOrder { order_id: order.id });
        assert!(r.ok);
    }
    let ReadResult::AvailableOrders(after) = eng.read(EngineQuery::GetAvailableOrders) else {
        panic!("expected orders");
    };
    assert!(after.orders.is_empty());
}

#[test]
fn export_state_roundtrip_preserves_player_summary() {
    let mut eng = GameEngineImpl::new(cfg("roundtrip-seed"));
    let _ = eng.apply(EngineCommand::BuyWorker);
    let ReadResult::PlayerSummary(before) = eng.read(EngineQuery::GetPlayerSummary) else {
        panic!("expected summary");
    };
    let state = eng.export_state();
    let eng2 = GameEngineImpl::from_state(state, cfg("roundtrip-seed"));
    let ReadResult::PlayerSummary(after) = eng2.read(EngineQuery::GetPlayerSummary) else {
        panic!("expected summary");
    };
    assert_eq!(after.money, before.money);
    assert_eq!(after.worker_count, before.worker_count);
}
