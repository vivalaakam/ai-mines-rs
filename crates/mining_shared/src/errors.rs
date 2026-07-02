//! Engine error type — результат неудачной `apply`-команды.
//!
//! Источник: TASKS.md T1.2, docs/engine-api.md:125-127.

use thiserror::Error;

/// Ошибка, возвращаемая `GameEngine::apply` в `ApplyResult::error`.
///
/// Все варианты — unit; контекст добавляется через `Display`-сообщения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Error)]
pub enum EngineError {
    /// Команда неизвестна или неприменима к текущему состоянию
    /// (но не из-за фазы — для фазы есть отдельный `InvalidPhase`).
    #[error("invalid command")]
    InvalidCommand,

    /// Команда не разрешена в текущей фазе смены
    /// (management-команды в `ShiftRunning`, tick в `ShiftPlanning` и т.п.).
    #[error("invalid phase for this command")]
    InvalidPhase,

    /// Суммарная свободная вместимость складов ресурса равна нулю,
    /// добыча ресурса приостановлена (`REQUIREMENTS.md`:43-46).
    #[error("storage for resource is full")]
    StorageFull,

    /// Работник занят и не может принять новую задачу.
    #[error("worker is busy")]
    WorkerBusy,

    /// Клетка занята, операция размещения/улучшения невозможна.
    #[error("cell is occupied")]
    CellOccupied,

    /// Клетка недостижима (`CellAccessibility::Unreachable`),
    /// операция с ней невозможна.
    #[error("target cell is unreachable")]
    Unreachable,

    /// Указанный объект (id) не найден.
    #[error("entity not found")]
    NotFound,

    /// Внутреннее недопустимое/несогласованное состояние engine.
    #[error("invalid engine state")]
    InvalidState,

    /// Зона спуска ещё недостижима (`create_next_level`).
    #[error("stairs area is not reachable")]
    StairsNotReachable,
}
