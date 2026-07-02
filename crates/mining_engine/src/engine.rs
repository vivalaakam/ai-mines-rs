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
use crate::queries::{CellInfo, EngineQuery, LevelOverview, ReadResult};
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
                // Tick разрешён только в ShiftRunning.
                if self.state.phase != GamePhase::ShiftRunning {
                    return ApplyResult {
                        ok: false,
                        error: Some(EngineError::InvalidPhase),
                        remaining_ticks: 0,
                        events: Vec::new(),
                    };
                }
                // T4.4: добыча за тики. Граница смены (300 ticks),
                // remaining_ticks, AutosaveRequested — T7.1/T7.3.
                crate::simulation::mining::run_mining_ticks(&mut self.state, ticks_passed);
                ApplyResult {
                    ok: true,
                    error: None,
                    remaining_ticks: 0,
                    events: Vec::new(),
                }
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
            // Ponytail: прочие команды — Phase 4+ (T4.x/T5.x/T6.x/T7.x).
            _ => ApplyResult {
                ok: false,
                error: Some(EngineError::InvalidCommand),
                remaining_ticks: 0,
                events: Vec::new(),
            },
        }
    }

    fn read(&self, query: EngineQuery) -> ReadResult {
        match query {
            EngineQuery::GetMoney => ReadResult::Money(self.state.money),
            EngineQuery::GetPhase => ReadResult::Phase(self.state.phase),
            EngineQuery::GetWorkers => ReadResult::Workers(Vec::new()),
            EngineQuery::GetStorages => ReadResult::Storages(Vec::new()),
            EngineQuery::GetOrders => ReadResult::Orders(Vec::new()),
            EngineQuery::GetCellInfo { .. } => {
                // Ponytail: реальный CellInfo — T4.4. Пока дефолт.
                ReadResult::CellInfo(default_cell_info())
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::{errors::EngineError, ids::ResourceId, types::Tick};

    use crate::state::{EngineState, GamePhase, NewGameConfig};

    fn cfg() -> NewGameConfig {
        NewGameConfig {
            seed_phrase: "test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 10,
            allow_worker_reassignment_during_shift: true,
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
