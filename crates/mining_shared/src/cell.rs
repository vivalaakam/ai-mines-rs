//! T1.4 — Cell types и компоненты.
//!
//! Типы клеток, компоненты (порода/ресурсы), видимость и достижимость
//! (docs/game-design.md §5/§6/§7, SYSTEM.md §5/§6/§7).
//! `CellAccessibility::Unreachable` — имя зафиксировано forward-reference
//! в `errors.rs`; не переименовывать.

use crate::ids::ResourceId;

/// Тип клетки (SYSTEM.md §5).
///
/// Строковые значения для persistence (`cell_type`): `empty` | `deposit` |
/// `obstacle` | `stairs_area` — маппинг выполняется на слое T8.x, здесь
/// только доменный enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CellKind {
    /// Пустота, проходимая клетка.
    Empty,
    /// Клетка с породой и/или ресурсами; после выработки всех компонентов → `Empty`.
    Deposit,
    /// Неразрушаемое препятствие.
    Obstacle,
    /// Часть пустой области спуска 3×3.
    StairsArea,
}

/// Вид компонента клетки (SYSTEM.md §7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComponentKind {
    /// Ресурс — попадает на склад.
    Resource,
    /// Порода — обычный компонент, исчезает при выработке, на склад не идёт.
    Rock,
}

/// Компонент клетки (SYSTEM.md §7). Не `Eq`: `ratio: f32` не реализует `Eq`.
///
/// `resource_id` = `None` для `ComponentKind::Rock`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellComponent {
    pub kind: ComponentKind,
    pub resource_id: Option<ResourceId>,
    pub initial_amount: u64,
    pub remaining_amount: u64,
    pub ratio: f32,
}

/// Видимость клетки игроком (SYSTEM.md §6).
///
/// Persistence (`visibility`): `unknown` | `scouted`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CellVisibility {
    /// Клетка не разведана.
    Unknown,
    /// Клетка разведана (виден состав); радиус 5 от достижимой пустой клетки.
    Scouted,
}

/// Достижимость клетки (SYSTEM.md §6).
///
/// Имя `Unreachable` зафиксировано forward-reference в `errors.rs`
/// (`CellAccessibility::Unreachable`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CellAccessibility {
    /// Пути от входа уровня нет.
    Unreachable,
    /// Есть путь от входа уровня.
    Reachable,
}
