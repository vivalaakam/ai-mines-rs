//! T2.3 — реализация `GameEngineImpl`: фабрика + базовые apply/read заглушки.
//!
//! Источник: docs/engine-api.md:9-24, TASKS.md T2.3.
//!
//! Ponytail: реальная обработка команд и генерация первого уровня
//! появляются в Phase 3-7 (T3.1-T3.4, T4.x, T5.x, T6.x, T7.x). Здесь —
//! минимальные заглушки, чтобы `GameEngine` компилировался и возвращал
//! осмысленные пустые результаты для нетривиальных запросов.

use std::collections::{HashMap, HashSet};

use mining_shared::{
    cell::{CellAccessibility, CellKind, CellVisibility},
    errors::EngineError,
    ids::ResourceId,
    types::{CellCoord, Money, Tick},
};

use crate::GameEngine;
use crate::commands::{ApplyResult, EngineCommand};
use crate::queries::{CellInfo, EngineQuery, LevelOverview, ReadResult};
use crate::state::{EngineState, GamePhase, NewGameConfig};

/// Реализация `GameEngine` (docs/engine-api.md:20-23).
///
/// Хранит только авторитетное состояние. `NewGameConfig` НЕ сохраняется:
/// генератор уровней (Phase 3) будет принимать конфиг явно при первом
/// запуске; хранение неиспользуемого поля здесь дало бы `dead_code`.
/// ponytail: при появлении генератора (T3.1) — пересмотреть, хранить ли
/// config для ленивого догенерирования чанков.
pub struct GameEngineImpl {
    state: EngineState,
}

impl GameEngineImpl {
    /// Создать engine для новой игры из `NewGameConfig`.
    ///
    /// Ponytail: реальная генерация стартового уровня 1 (стартовая зона 3×3,
    /// область 5×5 чанков, начальные работники, стартовый `unlocked_resources`)
    /// — Phase 3 (T3.1-T3.4) и T4.1. Здесь `new` создаёт минимальное пустое
    /// состояние: пустые коллекции, tick=0, phase=ShiftRunning, money=0,
    /// generator_version=1.
    pub fn new(config: NewGameConfig) -> Self {
        let state = EngineState {
            seed_phrase: config.seed_phrase,
            generator_version: 1,
            tick: Tick::new(0),
            phase: GamePhase::default(), // ShiftRunning
            money: Money::new(0),
            levels: HashMap::new(),
            chunks: HashMap::new(),
            cell_index: HashMap::new(),
            next_cell_id: 0,
            workers: HashMap::new(),
            storages: HashMap::new(),
            orders: HashMap::new(),
            // ponytail: стартовый unlocked resource (Stone=ResourceId(1)) —
            // вводится вместе с генерацией T3.x; пока пусто.
            unlocked_resources: HashSet::<ResourceId>::new(),
        };
        Self { state }
    }

    /// Восстановить engine из готового авторитетного состояния.
    ///
    /// Ponytail: валидация инвариантов (phase ∈ {ShiftRunning, ShiftPlanning},
    /// generator_version > 0, согласованность workers.assigned_cell ↔
    /// cells.occupied_by_worker) — Phase 3+ (полные модели T3.2/T4.1 и
    /// persistence-restore T8.x); сейчас единственные производители
    /// `EngineState` — `new()` и `export_state()` (round-trip).
    pub fn from_state(state: EngineState) -> Self {
        Self { state }
    }
}

impl GameEngine for GameEngineImpl {
    fn apply(&mut self, _command: EngineCommand) -> ApplyResult {
        // Ponytail: реальная обработка команд — Phase 3-7. Заглушка
        // отклоняет все команды как InvalidCommand (команда не реализована
        // в текущей фазе проекта). remaining_ticks=0: команда отклонена,
        // ни один тик не обработан.
        ApplyResult {
            ok: false,
            error: Some(EngineError::InvalidCommand),
            remaining_ticks: 0,
            events: Vec::new(),
        }
    }

    fn read(&self, query: EngineQuery) -> ReadResult {
        // Ponytail: полный read по реальному состоянию — Phase 3-7.
        // Тривиальные запросы (GetMoney, GetPhase) возвращают реальное
        // значение из state; остальные — пустые/умолчания.
        match query {
            EngineQuery::GetMoney => ReadResult::Money(self.state.money),
            EngineQuery::GetPhase => ReadResult::Phase(self.state.phase),
            EngineQuery::GetWorkers => ReadResult::Workers(Vec::new()),
            EngineQuery::GetStorages => ReadResult::Storages(Vec::new()),
            EngineQuery::GetOrders => ReadResult::Orders(Vec::new()),
            EngineQuery::GetCellInfo { .. } => {
                // Ponytail: реальный CellInfo — T3.2/T4.4. Пока дефолт.
                ReadResult::CellInfo(default_cell_info())
            }
            EngineQuery::GetLevelOverview { level_id } => {
                // Ponytail: реальный обзор уровня — T3.4. Пока заглушка.
                ReadResult::LevelOverview(LevelOverview {
                    id: level_id,
                    size: 0,
                    start_cell: CellCoord::new(0, 0),
                    descent_cell: CellCoord::new(0, 0),
                })
            }
            EngineQuery::GetScoutedArea { .. } => ReadResult::ScoutedArea(Vec::new()),
            EngineQuery::GetReachableCells { .. } => ReadResult::ReachableCells(Vec::new()),
        }
    }

    fn export_state(&self) -> EngineState {
        self.state.clone()
    }
}

/// Клетка по умолчанию для заглушки `GetCellInfo` (ponytail: T3.2/T4.4).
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
