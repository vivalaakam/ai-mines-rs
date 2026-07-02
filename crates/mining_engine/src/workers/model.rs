//! T4.1 — модель работника и скорость разработки по уровню.
//!
//! Источник: docs/game-design.md:63-66,83, TASKS.md T4.1.
//!
//! Скорость: `speed(L) = L` (как `lua/config/balance.lua` в ai-mines-go).

use mining_shared::ids::{CellId, WorkerId};

/// Сторона, с которой работник разрабатывает целевую клетку.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MiningSide {
    North,
    South,
    West,
    East,
}

/// Состояние работника (docs/persistence.md).
///
/// `Idle` — только legacy persistence; в рантайме работник `Working` или `BlockedByStorage`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkerStatus {
    Idle,
    #[default]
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
            state: WorkerStatus::Working,
            assigned_cell: None,
            target_cell: None,
        }
    }

    /// Скорость разработки: `level` компонент/тик (Go-reference).
    pub fn speed(&self) -> u64 {
        worker_speed(self.level)
    }
}

/// Скорость разработки работника уровня `level` (компонент/тик).
pub fn worker_speed(level: u32) -> u64 {
    level.max(1) as u64
}

/// Сторона placement относительно target (4-связность).
pub fn side_of(
    target: mining_shared::types::CellCoord,
    position: mining_shared::types::CellCoord,
) -> Option<MiningSide> {
    if position.0 == target.0 && position.1 == target.1 - 1 {
        Some(MiningSide::North)
    } else if position.0 == target.0 && position.1 == target.1 + 1 {
        Some(MiningSide::South)
    } else if position.0 == target.0 - 1 && position.1 == target.1 {
        Some(MiningSide::West)
    } else if position.0 == target.0 + 1 && position.1 == target.1 {
        Some(MiningSide::East)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_scales_linearly_with_level() {
        assert_eq!(worker_speed(1), 1);
        assert_eq!(worker_speed(2), 2);
        assert_eq!(worker_speed(3), 3);
        assert_eq!(worker_speed(5), 5);
        assert!(worker_speed(3) > worker_speed(2));
        assert_eq!(worker_speed(0), 1);
    }

    #[test]
    fn side_of_adjacent_cells() {
        use mining_shared::types::CellCoord;
        let t = CellCoord::new(10, 10);
        assert_eq!(side_of(t, CellCoord::new(10, 9)), Some(MiningSide::North));
        assert_eq!(side_of(t, CellCoord::new(10, 11)), Some(MiningSide::South));
        assert_eq!(side_of(t, CellCoord::new(9, 10)), Some(MiningSide::West));
        assert_eq!(side_of(t, CellCoord::new(11, 10)), Some(MiningSide::East));
        assert_eq!(side_of(t, CellCoord::new(10, 10)), None);
    }

    #[test]
    fn worker_new_starts_working_with_speed() {
        let w = Worker::new(WorkerId::new(7), 3);
        assert_eq!(w.id, WorkerId::new(7));
        assert_eq!(w.level, 3);
        assert_eq!(w.state, WorkerStatus::Working);
        assert!(w.assigned_cell.is_none());
        assert!(w.target_cell.is_none());
        assert_eq!(w.speed(), 3);
    }
}
