//! T4.1 — модель работника и скорость разработки по уровню.
//!
//! Источник: docs/game-design.md:63-66,83, TASKS.md T4.1.
//!
//! Скорость: `speed(L) = 2^(L-1)` компонент/тик (удвоение на каждый уровень).
//! Точная скорость не зафиксирована SYSTEM.md §18; используем рекомендацию
//! game-design.md:64. ponytail: целочисленная степень двойки; если спека
//! уточнит базовую скорость/формулу — заменить `worker_speed`.

use mining_shared::ids::{CellId, WorkerId};

/// Состояние работника (docs/game-design.md, persistence.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum WorkerStatus {
    #[default]
    Idle,
    Working,
    BlockedByStorage,
}

/// Работник (docs/persistence.md:134-141).
///
/// - `assigned_cell` — открытая достижимая клетка (placement), на которой
///   стоит работник; источник истины для `CellState.occupied_by_worker`
///   (docs/persistence.md:108, SYSTEM.md §9).
/// - `target_cell` — закрытая Deposit-клетка, на разработку которой работник
///   назначен (команда `AssignWorker` передаёт именно её). Равен `None`,
///   пока работник свободен.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worker {
    pub id: WorkerId,
    pub level: u32,
    pub state: WorkerStatus,
    pub assigned_cell: Option<CellId>,
    pub target_cell: Option<CellId>,
}

impl Worker {
    /// Создать свободного работника уровня `level` с заданным id.
    pub fn new(id: WorkerId, level: u32) -> Self {
        Self {
            id,
            level,
            state: WorkerStatus::Idle,
            assigned_cell: None,
            target_cell: None,
        }
    }

    /// Скорость разработки: `2^(level-1)` компонент/тик.
    pub fn speed(&self) -> u64 {
        worker_speed(self.level)
    }
}

/// Скорость разработки работника уровня `level` (компонент/тик).
///
/// `level == 0` трактуется как 1 (защита от underflow; ponytail: уровень ≥1
/// по спеке, но защита дешёвая).
pub fn worker_speed(level: u32) -> u64 {
    if level == 0 {
        return 1;
    }
    // ponytail: насыщаем сдвиг при level >= 64 (нереально, но дёшево и без panic).
    let shift = (level - 1).min(63);
    1u64 << shift
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_doubles_per_level() {
        // Уровень → скорость: удвоение на каждый уровень (требование задачи).
        assert_eq!(worker_speed(1), 1);
        assert_eq!(worker_speed(2), 2);
        assert_eq!(worker_speed(3), 4);
        assert_eq!(worker_speed(4), 8);
        // Монотонность.
        assert!(worker_speed(3) > worker_speed(2));
        assert!(worker_speed(2) > worker_speed(1));
        // Защита level==0.
        assert_eq!(worker_speed(0), 1);
        // Насыщение сдвига: level>=64 не паникует, фиксируется на 2^63.
        assert_eq!(worker_speed(64), 1u64 << 63);
        assert_eq!(worker_speed(100), 1u64 << 63);
    }

    #[test]
    fn worker_new_is_idle_with_speed() {
        let w = Worker::new(WorkerId::new(7), 3);
        assert_eq!(w.id, WorkerId::new(7));
        assert_eq!(w.level, 3);
        assert_eq!(w.state, WorkerStatus::Idle);
        assert!(w.assigned_cell.is_none());
        assert!(w.target_cell.is_none());
        assert_eq!(w.speed(), 4);
    }
}
