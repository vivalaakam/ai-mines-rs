//! T2.3 — реализация `GameEngineImpl`: фабрика + apply/read.

use std::collections::{HashMap, HashSet};

use mining_shared::{
    cell::{CellAccessibility, CellKind, CellVisibility},
    errors::EngineError,
    ids::{LevelId, ResourceId, StorageId},
    resources::RESOURCES,
    types::{CellCoord, Money, Tick},
};

use crate::GameEngine;
use crate::commands::{ApplyResult, EngineCommand, EngineEvent};
use crate::generation::generator_markov::MARKOV_GEN_VERSION;
use crate::generation::level::{create_level, level_size};
use crate::queries::{CellInfo, EngineQuery, LevelOverview, OrderView, ReadResult, StorageView};
use crate::simulation::levels::create_next_level;
use crate::simulation::{orders, reachability, storage, visibility};
use crate::state::{EngineState, LevelState, NewGameConfig, StorageState};

/// Реализация `GameEngine`.
pub struct GameEngineImpl {
    state: EngineState,
    config: NewGameConfig,
}

impl GameEngineImpl {
    pub fn new(config: NewGameConfig) -> Self {
        let mut state = EngineState {
            seed_phrase: config.seed_phrase.clone(),
            generator_version: MARKOV_GEN_VERSION,
            tick: Tick::new(0),
            money: Money::new(config.balance.starting_money_cents),
            rules_config: config.rules.clone(),
            highest_unlocked_worker_level: 1,
            levels: HashMap::new(),
            chunks: HashMap::new(),
            cell_index: HashMap::new(),
            next_cell_id: 0,
            workers: HashMap::new(),
            next_worker_id: 0,
            storages: HashMap::new(),
            orders: HashMap::new(),
            unlocked_resources: HashSet::from([ResourceId::new(1)]),
            reachable_cells: HashMap::new(),
            scouted_cells: HashMap::new(),
        };

        init_default_storages(&mut state);

        let level_id = LevelId::new(1);
        let (start_cell, descent_cell) = create_level(&mut state, level_id, &config);
        let size = level_size(
            1,
            config.base_level_size,
            config.level_size_multiplier,
            config.max_level_size,
        );
        state.levels.insert(
            level_id,
            LevelState {
                id: level_id,
                depth: 1,
                size,
                start_cell,
                descent_cell,
                is_current: true,
                stairs_reachable: false,
                next_level_id: None,
            },
        );
        crate::generation::lazy::ensure_coverage(&mut state, level_id);
        reachability::refresh_reachable(&mut state, level_id);
        visibility::refresh_scouted(&mut state, level_id);
        orders::replenish(&mut state);

        Self { state, config }
    }

    pub fn from_state(state: EngineState, config: NewGameConfig) -> Self {
        debug_assert_eq!(
            config.seed_phrase, state.seed_phrase,
            "from_state: config.seed_phrase must match state.seed_phrase"
        );
        Self { state, config }
    }
}

fn init_default_storages(state: &mut EngineState) {
    for (idx, resource) in RESOURCES.iter().enumerate() {
        let id = StorageId::new((idx + 1) as u32);
        state.storages.insert(
            id,
            StorageState {
                id,
                resource_id: resource.id,
                upgrade_level: 1,
                capacity: u64::MAX,
                stored_amount: 0,
            },
        );
    }
}

impl GameEngine for GameEngineImpl {
    fn apply(&mut self, command: EngineCommand) -> ApplyResult {
        match command {
            EngineCommand::DescendToLevel => {
                let from_id = match self.state.levels.iter().find(|(_, l)| l.is_current) {
                    Some((id, l)) => {
                        if !l.stairs_reachable {
                            return ApplyResult {
                                ok: false,
                                error: Some(EngineError::StairsNotReachable),
                                remaining_ticks: 0,
                                events: Vec::new(),
                                data: None,
                            };
                        }
                        *id
                    }
                    None => {
                        return ApplyResult {
                            ok: false,
                            error: Some(EngineError::InvalidState),
                            remaining_ticks: 0,
                            events: Vec::new(),
                            data: None,
                        };
                    }
                };
                let result = create_next_level(&mut self.state, &self.config, from_id);
                if !result.ok {
                    return result;
                }
                let next_id = self.state.levels[&from_id]
                    .next_level_id
                    .expect("create_next_level sets next_level_id");
                for l in self.state.levels.values_mut() {
                    l.is_current = false;
                }
                if let Some(level) = self.state.levels.get_mut(&next_id) {
                    level.is_current = true;
                }
                result
            }
            EngineCommand::CreateNextLevel { from_level_id } => {
                create_next_level(&mut self.state, &self.config, from_level_id)
            }
            EngineCommand::AssignWorkerToDeposit {
                worker_id,
                level_id,
                target_cell_id,
            } => crate::workers::assignment::assign_worker_to_deposit(
                &mut self.state,
                worker_id,
                level_id,
                target_cell_id,
            ),
            EngineCommand::PlaceWorker {
                worker_id,
                level_id,
                cell_id,
            } => crate::workers::management::move_worker_to_cell(
                &mut self.state,
                worker_id,
                level_id,
                cell_id,
            ),
            EngineCommand::AssignWorker { worker_id, cell_id } => {
                crate::workers::assignment::assign_worker(&mut self.state, worker_id, cell_id)
            }
            EngineCommand::UnassignWorker { worker_id } => {
                crate::workers::assignment::unassign_worker(&mut self.state, worker_id)
            }
            EngineCommand::StopWorker { worker_id } => {
                crate::workers::assignment::stop_worker(&mut self.state, worker_id)
            }
            EngineCommand::AssignWorkerToTargetCell {
                worker_id,
                target_cell_id,
                position_cell_id,
            } => crate::workers::assignment::assign_worker_to_target_cell(
                &mut self.state,
                worker_id,
                target_cell_id,
                position_cell_id,
            ),
            EngineCommand::Tick { ticks_passed } => {
                crate::simulation::tick::advance(&mut self.state, ticks_passed)
            }
            EngineCommand::DevelopCell { cell_id: _ } => ApplyResult {
                ok: true,
                error: None,
                remaining_ticks: 0,
                events: Vec::new(),
                data: None,
            },
            EngineCommand::BuyWorker => crate::workers::management::buy_worker(&mut self.state),
            EngineCommand::MergeWorkers { a, b } => {
                crate::workers::management::merge_workers(&mut self.state, a, b)
            }
            EngineCommand::BuyStorage { resource_id } => {
                storage::buy_storage(&mut self.state, resource_id)
            }
            EngineCommand::UpgradeStorage { storage_id } => {
                storage::upgrade_storage(&mut self.state, storage_id)
            }
            EngineCommand::AcceptOrder { order_id } => {
                orders::accept_order(&mut self.state, order_id)
            }
            EngineCommand::DeclineOrder { order_id } => {
                orders::decline_order(&mut self.state, order_id)
            }
            EngineCommand::SetOrderPriority { order_id, priority } => {
                orders::set_order_priority(&mut self.state, order_id, priority)
            }
            EngineCommand::Save => ApplyResult {
                ok: true,
                error: None,
                remaining_ticks: 0,
                events: vec![EngineEvent::AutosaveRequested],
                data: None,
            },
        }
    }

    fn read(&self, query: EngineQuery) -> ReadResult {
        match query {
            EngineQuery::GetMoney => ReadResult::Money(self.state.money),
            EngineQuery::GetGameTime => {
                ReadResult::GameTime(crate::read::get_game_time(&self.state))
            }
            EngineQuery::GetLevelView { level_id, viewport } => ReadResult::LevelView(
                crate::read::get_level_view(&self.state, level_id, viewport).unwrap_or(
                    crate::read::LevelView {
                        level_id,
                        depth: 0,
                        stairs_reachable: false,
                        next_level_id: None,
                        cells: Vec::new(),
                        workers: Vec::new(),
                        bounds: None,
                    },
                ),
            ),
            EngineQuery::GetAvailableOrders => ReadResult::AvailableOrders(
                crate::read::get_orders_snapshot(&self.state, crate::state::OrderStatus::Available),
            ),
            EngineQuery::GetActiveOrders => ReadResult::ActiveOrders(
                crate::read::get_orders_snapshot(&self.state, crate::state::OrderStatus::Accepted),
            ),
            EngineQuery::GetResources => {
                ReadResult::Resources(crate::read::get_resources_snapshot(&self.state))
            }
            EngineQuery::GetPlayerSummary => {
                ReadResult::PlayerSummary(crate::read::get_player_summary(&self.state))
            }
            EngineQuery::GetWorkers => {
                ReadResult::Workers(crate::read::get_workers_snapshot(&self.state))
            }
            EngineQuery::GetStorages => ReadResult::Storages(storage_views(&self.state)),
            EngineQuery::GetOrders => ReadResult::Orders(order_views(&self.state)),
            EngineQuery::GetCellInfo { cell_id } => ReadResult::CellInfo(
                self.state
                    .cell_index
                    .get(&cell_id)
                    .and_then(|(level, coord)| {
                        crate::state::cell_access::cell_by_coord(&self.state, *level, *coord)
                    })
                    .map(|cell| CellInfo {
                        kind: cell.kind,
                        components: cell.components.clone(),
                        visibility: cell.visibility,
                        accessibility: cell.accessibility,
                        occupied_by_worker: cell.occupied_by_worker,
                        progress: cell.progress,
                        work_target: cell.work_target,
                    })
                    .unwrap_or_else(default_cell_info),
            ),
            EngineQuery::GetLevelOverview { level_id } => {
                ReadResult::LevelOverview(match self.state.levels.get(&level_id) {
                    Some(l) => LevelOverview {
                        id: l.id,
                        depth: l.depth,
                        size: l.size,
                        start_cell: l.start_cell,
                        descent_cell: l.descent_cell,
                        stairs_reachable: l.stairs_reachable,
                        next_level_id: l.next_level_id,
                    },
                    None => LevelOverview {
                        id: level_id,
                        depth: 0,
                        size: 0,
                        start_cell: CellCoord::new(0, 0),
                        descent_cell: CellCoord::new(0, 0),
                        stairs_reachable: false,
                        next_level_id: None,
                    },
                })
            }
            EngineQuery::GetScoutedArea { level_id } => ReadResult::ScoutedArea(
                self.state
                    .scouted_cells
                    .get(&level_id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .collect(),
            ),
            EngineQuery::GetReachableCells { level_id } => ReadResult::ReachableCells(
                self.state
                    .reachable_cells
                    .get(&level_id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .collect(),
            ),
        }
    }

    fn export_state(&self) -> EngineState {
        self.state.clone()
    }
}

fn default_cell_info() -> CellInfo {
    CellInfo {
        kind: CellKind::Empty,
        components: Vec::new(),
        visibility: CellVisibility::Unknown,
        accessibility: CellAccessibility::Unreachable,
        occupied_by_worker: None,
        progress: 0,
        work_target: 0,
    }
}

fn order_views(state: &EngineState) -> Vec<OrderView> {
    let mut views: Vec<_> = state
        .orders
        .values()
        .map(crate::queries::order_to_view)
        .collect();
    views.sort_by_key(|o| o.id);
    views
}

fn storage_views(state: &EngineState) -> Vec<StorageView> {
    let mut views: Vec<_> = state
        .storages
        .values()
        .map(|s| StorageView {
            id: s.id,
            resource_id: s.resource_id,
            upgrade_level: s.upgrade_level,
            capacity: s.capacity,
            stored_amount: s.stored_amount,
        })
        .collect();
    views.sort_by_key(|s| s.id);
    views
}

#[cfg(test)]
mod tests {
    use super::*;
    use mining_shared::ids::ResourceId;

    use crate::state::RulesConfig;

    fn cfg() -> NewGameConfig {
        NewGameConfig {
            seed_phrase: "test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 10,
            balance: crate::state::BalanceConfig::default(),
            rules: RulesConfig::default(),
        }
    }

    #[test]
    fn new_game_starts_with_money_orders_and_storages() {
        let engine = GameEngineImpl::new(cfg());
        let state = engine.export_state();
        assert_eq!(state.money, Money::new(100));
        assert_eq!(state.storages.len(), RESOURCES.len());
        assert_eq!(state.orders.len(), 3);
        assert!(state.unlocked_resources.contains(&ResourceId::new(1)));
    }

    #[test]
    fn tick_always_succeeds() {
        let mut engine = GameEngineImpl::new(cfg());
        let r = engine.apply(EngineCommand::Tick { ticks_passed: 3 });
        assert!(r.ok);
        assert_eq!(engine.export_state().tick, Tick::new(3));
    }

    #[test]
    fn merge_two_workers_updates_count_and_level() {
        let mut engine = GameEngineImpl::new(cfg());
        engine.apply(EngineCommand::BuyWorker);
        engine.apply(EngineCommand::BuyWorker);
        let ReadResult::Workers(before) = engine.read(EngineQuery::GetWorkers) else {
            panic!("expected workers snapshot");
        };
        assert_eq!(before.workers.len(), 2);
        let a = before.workers[0].id;
        let b = before.workers[1].id;
        assert_eq!(before.workers[0].level, 1);
        assert!(engine.apply(EngineCommand::MergeWorkers { a, b }).ok);
        let ReadResult::PlayerSummary(summary) = engine.read(EngineQuery::GetPlayerSummary) else {
            panic!("expected player summary");
        };
        assert_eq!(summary.worker_count, 1);
        let ReadResult::Workers(after) = engine.read(EngineQuery::GetWorkers) else {
            panic!("expected workers snapshot");
        };
        assert_eq!(after.workers.len(), 1);
        assert_eq!(after.workers[0].level, 2);
    }
}
