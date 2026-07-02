//! mining_engine: pure game logic, no Bevy/SQLite/render deps.
//!
//! T2.2 — публичный контракт: `GameEngine` trait + типы команд/запросов.
//! T2.3 — реализация `GameEngineImpl` (`engine.rs`).

pub mod commands;
pub mod engine;
pub mod generation;
pub mod queries;
pub mod read;
pub mod simulation;
pub mod state;
pub mod workers;

pub use commands::{ApplyData, ApplyResult, EngineCommand, EngineEvent};
pub use engine::GameEngineImpl;
pub use queries::{
    CellInfo, EngineQuery, LevelOverview, OrderView, ReadResult, StorageView, WorkerView,
};
pub use read::{
    GameTimeView, LevelView, PlayerSummary, ResourcesSnapshot, Viewport, WorkersSnapshot,
};
pub use state::{EngineState, NewGameConfig, RulesConfig};

/// Публичный контракт engine (docs/engine-api.md:13-18).
///
/// Все мутации состояния — только через `apply`; `read` не мутирует и не
/// досчитывает время (time-based механики обновляются только через
/// `apply(Tick)`). Реализация — `GameEngineImpl` (T2.3, `engine.rs`).
pub trait GameEngine {
    /// Применить команду к состоянию. Синхронный.
    fn apply(&mut self, command: EngineCommand) -> ApplyResult;

    /// Только чтение; не мутирует состояние и не продвигает время.
    fn read(&self, query: EngineQuery) -> ReadResult;

    /// Снимок авторитетного состояния для сохранения через persistence adapter.
    fn export_state(&self) -> EngineState;
}
