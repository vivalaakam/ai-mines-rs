//! T2.2 — команды engine и результат их применения.

use mining_shared::{
    errors::EngineError,
    ids::{CellId, LevelId, OrderId, ResourceId, StorageId, WorkerId},
};

/// Optional structured payload (Go apply `data` field).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyData {
    LevelCreated { level_id: LevelId, depth: u32 },
}

/// Команда, подаваемая в `GameEngine::apply`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineCommand {
    /// Продвинуть время на `ticks_passed` тиков.
    Tick { ticks_passed: u64 },
    /// Начать разработку закрытой клетки назначенными работниками.
    DevelopCell { cell_id: CellId },
    /// Назначить свободного работника на клетку.
    AssignWorker {
        worker_id: WorkerId,
        cell_id: CellId,
    },
    /// Снять работника без штрафа; прогресс сохраняется.
    UnassignWorker { worker_id: WorkerId },
    /// Остановить работника (Go `stop_worker`): снять с клетки, idle.
    StopWorker { worker_id: WorkerId },
    /// Явное назначение target + position (Go `assign_worker_to_target_cell`).
    AssignWorkerToTargetCell {
        worker_id: WorkerId,
        target_cell_id: CellId,
        position_cell_id: CellId,
    },
    /// Купить работника (уровень по правилу unlock).
    BuyWorker,
    /// Объединить 2 свободных работников одного уровня в 1 следующего.
    MergeWorkers { a: WorkerId, b: WorkerId },
    /// Создать новый склад для ресурса.
    BuyStorage { resource_id: ResourceId },
    /// Увеличить level склада → увеличить capacity.
    UpgradeStorage { storage_id: StorageId },
    /// Принять заказ (instant complete если ресурсы есть, иначе accepted).
    AcceptOrder { order_id: OrderId },
    /// Отклонить заказ (только из `available`).
    DeclineOrder { order_id: OrderId },
    /// Установить приоритет заказа.
    SetOrderPriority { order_id: OrderId, priority: u32 },
    /// Ручное сохранение; внешний слой зовёт persistence adapter.
    Save,
    /// Спуск на следующий уровень: создать (если нужно) и переключить current.
    DescendToLevel,
    /// Создать следующий уровень без переключения (Go `create_next_level`).
    CreateNextLevel { from_level_id: LevelId },
    /// Drag-drop: остановить при необходимости и назначить на deposit.
    AssignWorkerToDeposit {
        worker_id: WorkerId,
        level_id: LevelId,
        target_cell_id: CellId,
    },
    /// Переместить idle-работника на проходимую клетку (Go `place_idle_worker`).
    PlaceWorker {
        worker_id: WorkerId,
        level_id: LevelId,
        cell_id: CellId,
    },
}

/// Результат `GameEngine::apply`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyResult {
    pub ok: bool,
    pub error: Option<EngineError>,
    pub remaining_ticks: u64,
    pub events: Vec<EngineEvent>,
    pub data: Option<ApplyData>,
}

/// Событие, сгенерированное командой.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EngineEvent {
    /// Запрос автосейва (Save или периодический таймер в UI-слое).
    AutosaveRequested,
}
