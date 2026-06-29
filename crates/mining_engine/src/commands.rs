//! T2.2 — команды engine и результат их применения.
//!
//! Источник: docs/engine-api.md:63-127. 15 вариантов `EngineCommand`,
//! `ApplyResult`, `EngineEvent`, `ShiftCompletedReason`.

use mining_shared::{
    errors::EngineError,
    ids::{CellId, OrderId, ResourceId, StorageId, WorkerId},
};

/// Команда, подаваемая в `GameEngine::apply` (docs/engine-api.md:69-85).
///
/// 15 вариантов. Фазовые ограничения проверяются в `apply`:
/// management-команды разрешены только в `ShiftPlanning`; помеченные
/// `depends` (`DevelopCell`/`AssignWorker`/`UnassignWorker`) управляются
/// конфигом `allow_worker_reassignment_during_shift`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineCommand {
    /// Продвинуть время на `ticks_passed` тиков (до конца смены включительно).
    Tick { ticks_passed: u64 },
    /// Ускорить до конца текущей смены.
    FastForwardToShiftEnd,
    /// Начать следующую смену (только из `ShiftPlanning`).
    StartNextShift,
    /// Начать разработку закрытой клетки назначенными работниками.
    DevelopCell { cell_id: CellId },
    /// Назначить свободного работника на клетку.
    AssignWorker {
        worker_id: WorkerId,
        cell_id: CellId,
    },
    /// Снять работника без штрафа; прогресс сохраняется.
    UnassignWorker { worker_id: WorkerId },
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
    /// Ручное сохранение; engine возвращает результат, внешний слой зовёт persistence.
    Save,
    /// Спуск на следующий уровень (после расчистки зоны спуска 3×3).
    DescendToLevel,
}

/// Результат `GameEngine::apply` (docs/engine-api.md:110-117).
///
/// `remaining_ticks` — неиспользованные тики для `Tick` через границу смены
/// (для прочих команд = 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyResult {
    pub ok: bool,
    pub error: Option<EngineError>,
    pub remaining_ticks: u64,
    pub events: Vec<EngineEvent>,
}

/// Событие, сгенерированное командой (docs/engine-api.md:134-144).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EngineEvent {
    /// Смена завершена; внешний application layer должен сохранить состояние
    /// через persistence adapter (SYSTEM.md §14).
    AutosaveRequested { reason: ShiftCompletedReason },
}

/// Причина запроса автосейва (docs/engine-api.md:142-144).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShiftCompletedReason {
    /// Смена завершена — триггер автосейва.
    ShiftCompleted,
}
