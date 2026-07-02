//! T2.3/T3.4 — реализация `GameEngineImpl`: фабрика + apply/read.
//!
//! Источник: docs/engine-api.md:9-24, TASKS.md T2.3/T3.4.
//!
//! T3.4: `new` генерирует стартовый уровень 1, `apply` обрабатывает
//! `DescendToLevel`, `read` `GetLevelOverview` возвращает реальные данные.
//! Прочие команды/запросы — заглушки до Phase 4+.

use std::collections::{HashMap, HashSet};

use mining_shared::{
    cell::{CellAccessibility, CellKind, CellVisibility},
    errors::EngineError,
    ids::{LevelId, ResourceId},
    types::{CellCoord, Money, Tick},
};

use crate::GameEngine;
use crate::commands::{ApplyResult, EngineCommand};
use crate::generation::level::{create_level, level_size};
use crate::queries::{
    CellInfo, EngineQuery, LevelOverview, OrderView, ReadResult, StorageView, WorkerView,
};
use crate::state::{EngineState, GamePhase, LevelState, NewGameConfig};

/// Реализация `GameEngine` (docs/engine-api.md:20-23).
///
/// Хранит авторитетное состояние и `NewGameConfig` (нужен для ленивого
/// создания следующих уровней в `DescendToLevel`).
pub struct GameEngineImpl {
    state: EngineState,
    config: NewGameConfig,
}

impl GameEngineImpl {
    /// Создать engine для новой игры из `NewGameConfig`.
    ///
    /// Генерирует стартовый уровень 1 (`create_level`), добавляет его в
    /// `state.levels` с `is_current=true` и открывает Stone
    /// (`ResourceId::new(1)`) в `unlocked_resources`.
    pub fn new(config: NewGameConfig) -> Self {
        let mut state = EngineState {
            seed_phrase: config.seed_phrase.clone(),
            generator_version: 1,
            tick: Tick::new(0),
            phase: GamePhase::default(), // ShiftRunning
            money: Money::new(0),
            levels: HashMap::new(),
            chunks: HashMap::new(),
            cell_index: HashMap::new(),
            next_cell_id: 0,
            workers: HashMap::new(),
            next_worker_id: 0,
            storages: HashMap::new(),
            orders: HashMap::new(),
            // Stone (ResourceId(1)) открыт с начала игры (MVP).
            unlocked_resources: HashSet::from([ResourceId::new(1)]),
            reachable_cells: HashMap::new(),
            scouted_cells: HashMap::new(),
        };

        // Стартовый уровень 1.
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
                size,
                start_cell,
                descent_cell,
                is_current: true,
            },
        );
        // Достижимость + видимость + ленивая догенерация чанков до покрытия (T3.7).
        crate::generation::lazy::ensure_coverage(&mut state, level_id);

        Self { state, config }
    }

    /// Восстановить engine из готового авторитетного состояния + конфиг.
    ///
    /// Ponytail: валидация инвариантов (phase ∈ {ShiftRunning, ShiftPlanning},
    /// generator_version > 0, согласованность workers.assigned_cell ↔
    /// cells.occupied_by_worker) — Phase 3+ (полные модели T3.2/T4.1 и
    /// persistence-restore T8.x).
    pub fn from_state(state: EngineState, config: NewGameConfig) -> Self {
        // Инвариант: seed генерации в state и в config — одна и та же фраза.
        // ponytail: только debug-проверка; полная валидация конфига/инвариантов — T8.x.
        debug_assert_eq!(
            config.seed_phrase, state.seed_phrase,
            "from_state: config.seed_phrase must match state.seed_phrase"
        );
        Self { state, config }
    }
}

impl GameEngine for GameEngineImpl {
    fn apply(&mut self, command: EngineCommand) -> ApplyResult {
        match command {
            EngineCommand::DescendToLevel => {
                // Разрешено только в ShiftPlanning.
                if self.state.phase != GamePhase::ShiftPlanning {
                    return ApplyResult {
                        ok: false,
                        error: Some(EngineError::InvalidPhase),
                        remaining_ticks: 0,
                        events: Vec::new(),
                    };
                }
                // Текущий уровень → next_depth = id+1. Если текущего нет —
                // состояние повреждено (нет is_current), не создаём уровень 1
                // поверх существующих молча.
                let next_depth = match self.state.levels.iter().find(|(_, l)| l.is_current) {
                    Some((id, _)) => id.get() + 1,
                    None => {
                        return ApplyResult {
                            ok: false,
                            error: Some(EngineError::InvalidState),
                            remaining_ticks: 0,
                            events: Vec::new(),
                        };
                    }
                };
                // ponytail: clearance gate (достижимость зоны спуска 3×3) —
                // T3.5/T4; здесь уровень создаётся без проверки gate.
                for l in self.state.levels.values_mut() {
                    l.is_current = false;
                }
                let next_id = LevelId::new(next_depth);
                let (start_cell, descent_cell) =
                    create_level(&mut self.state, next_id, &self.config);
                let size = level_size(
                    next_depth,
                    self.config.base_level_size,
                    self.config.level_size_multiplier,
                    self.config.max_level_size,
                );
                self.state.levels.insert(
                    next_id,
                    LevelState {
                        id: next_id,
                        size,
                        start_cell,
                        descent_cell,
                        is_current: true,
                    },
                );
                // Достижимость + видимость + ленивая догенерация до покрытия (T3.7).
                crate::generation::lazy::ensure_coverage(&mut self.state, next_id);
                ApplyResult {
                    ok: true,
                    error: None,
                    remaining_ticks: 0,
                    events: Vec::new(),
                }
            }
            EngineCommand::AssignWorker { worker_id, cell_id } => {
                crate::workers::assignment::assign_worker(
                    &mut self.state,
                    &self.config,
                    worker_id,
                    cell_id,
                )
            }
            EngineCommand::UnassignWorker { worker_id } => {
                crate::workers::assignment::unassign_worker(
                    &mut self.state,
                    &self.config,
                    worker_id,
                )
            }
            EngineCommand::Tick { ticks_passed } => {
                crate::simulation::shift::tick(&mut self.state, ticks_passed)
            }
            EngineCommand::DevelopCell { cell_id: _ } => {
                // Добыча идёт по Working-работникам с target_cell (T4.3 assign уже
                // запускает). DevelopCell — no-op для совместимости API;
                // work_target/UI-полоска прогресса — T10.2.
                ApplyResult {
                    ok: true,
                    error: None,
                    remaining_ticks: 0,
                    events: Vec::new(),
                }
            }
            EngineCommand::BuyWorker => crate::workers::management::buy_worker(&mut self.state),
            EngineCommand::MergeWorkers { a, b } => {
                crate::workers::management::merge_workers(&mut self.state, a, b)
            }
            EngineCommand::BuyStorage { resource_id } => {
                crate::simulation::storage::buy_storage(&mut self.state, resource_id)
            }
            EngineCommand::UpgradeStorage { storage_id } => {
                crate::simulation::storage::upgrade_storage(&mut self.state, storage_id)
            }
            EngineCommand::AcceptOrder { order_id } => {
                crate::simulation::orders::accept_order(&mut self.state, order_id)
            }
            EngineCommand::DeclineOrder { order_id } => {
                crate::simulation::orders::decline_order(&mut self.state, order_id)
            }
            EngineCommand::SetOrderPriority { order_id, priority } => {
                crate::simulation::orders::set_order_priority(&mut self.state, order_id, priority)
            }
            EngineCommand::FastForwardToShiftEnd => {
                crate::simulation::shift::fast_forward_to_shift_end(&mut self.state)
            }
            EngineCommand::StartNextShift => {
                crate::simulation::shift::start_next_shift(&mut self.state)
            }
            EngineCommand::Save => ApplyResult {
                ok: true,
                error: None,
                remaining_ticks: 0,
                events: vec![crate::commands::EngineEvent::AutosaveRequested {
                    reason: crate::commands::ShiftCompletedReason::ShiftCompleted,
                }],
            },
        }
    }

    fn read(&self, query: EngineQuery) -> ReadResult {
        match query {
            EngineQuery::GetMoney => ReadResult::Money(self.state.money),
            EngineQuery::GetPhase => ReadResult::Phase(self.state.phase),
            EngineQuery::GetWorkers => ReadResult::Workers(worker_views(&self.state)),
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
                        size: l.size,
                        start_cell: l.start_cell,
                        descent_cell: l.descent_cell,
                    },
                    None => LevelOverview {
                        id: level_id,
                        size: 0,
                        start_cell: CellCoord::new(0, 0),
                        descent_cell: CellCoord::new(0, 0),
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

/// Клетка по умолчанию для заглушки `GetCellInfo` (ponytail: T4.4).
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

fn worker_views(state: &EngineState) -> Vec<WorkerView> {
    let mut views: Vec<_> = state
        .workers
        .values()
        .map(|w| WorkerView {
            id: w.id,
            level: w.level,
            status: w.state,
            assigned_cell: w.assigned_cell,
        })
        .collect();
    views.sort_by_key(|w| w.id);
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

fn order_views(state: &EngineState) -> Vec<OrderView> {
    let mut views: Vec<_> = state
        .orders
        .values()
        .map(|o| OrderView {
            id: o.id,
            requirements: o.requirements.clone(),
            reward_money: o.reward_money,
            status: o.status,
            expires_at_tick: o.expires_at_tick,
            priority: o.priority,
        })
        .collect();
    views.sort_by_key(|o| o.id);
    views
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::{errors::EngineError, ids::ResourceId, types::Tick};

    use crate::state::{BalanceConfig, EngineState, GamePhase, NewGameConfig};

    fn cfg() -> NewGameConfig {
        NewGameConfig {
            seed_phrase: "test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 10,
            allow_worker_reassignment_during_shift: true,
            balance: BalanceConfig::default(),
        }
    }

    /// Минимальный engine в фазе ShiftPlanning (без сгенерированных уровней).
    fn engine_in_planning() -> GameEngineImpl {
        let state = EngineState {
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
            unlocked_resources: HashSet::from([ResourceId::new(1)]),
            reachable_cells: HashMap::new(),
            scouted_cells: HashMap::new(),
        };
        GameEngineImpl::from_state(state, cfg())
    }

    #[test]
    fn tick_rejected_in_shift_planning() {
        // Tick разрешён только в ShiftRunning; в ShiftPlanning → InvalidPhase.
        let mut engine = engine_in_planning();
        let r = engine.apply(EngineCommand::Tick { ticks_passed: 1 });
        assert!(!r.ok);
        assert_eq!(r.error, Some(EngineError::InvalidPhase));
        assert_eq!(r.remaining_ticks, 0);
    }
}
