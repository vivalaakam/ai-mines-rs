//! T4.2 — трудоёмкость разработки клетки.
//!
//! Источник: docs/game-design.md:252-264, TASKS.md T4.2.
//!
//! `cost = base_cost(depth) * distance_factor(dist) * resource_factor(rid)`:
//! базовая трудоёмкость растёт линейно с глубиной; `distance_factor > 1` и
//! растёт с расстоянием от входа; `resource_factor` — через `min_depth`
//! (поле `hardness` в таблице ресурсов отсутствует — используем `min_depth`
//! как proxy). Точные коэффициенты спекой не зафиксированы → `BalanceConfig`
//! (T10.2).
//!
//! ponytail: целочисленная формула, константы изолированы для замены в T10.2.
//! Метрика расстояния — Manhattan (спека метрику не фиксирует; Manhattan как
//! простейшая 4-связная).

use mining_shared::{cell::CellKind, ids::ResourceId, resources::resource_by_id};

/// Базовая трудоёмкость при `depth = 0` (ponytail: BalanceConfig T10.2).
const BASE_COST: u64 = 10;
/// Прирост базовой трудоёмкости на единицу глубины уровня.
const DEPTH_STEP: u64 = 10;
/// Прирост множителя расстояния на единицу Manhattan-расстояния от входа.
const DIST_STEP: u64 = 1;

/// Трудоёмкость разработки клетки (в единицах «тик·скорость»: `progress` за
/// tick = `sum(worker_speeds)`, completion при `progress >= cost`).
///
/// `depth` — глубина уровня (= `LevelId`). `distance_from_entrance` —
/// Manhattan от `LevelState::start_cell` до клетки. `resource` — первый
/// `Resource`-компонент клетки (`Some(rid)`); `None` для rock-only `Deposit`
/// (factor = 1).
///
/// `Empty`/`StairsArea` → 0 (не разрабатываются); `Obstacle` → `u64::MAX`
/// (неразрушаем; разработка не назначается — caller не должен использовать
/// это значение, оно лишь сигнализирует невозможность).
pub fn cell_development_cost(
    depth: u32,
    distance_from_entrance: u32,
    kind: CellKind,
    resource: Option<ResourceId>,
) -> u64 {
    match kind {
        CellKind::Empty | CellKind::StairsArea => 0,
        CellKind::Obstacle => u64::MAX,
        CellKind::Deposit => {
            let base = BASE_COST.saturating_add((depth as u64).saturating_mul(DEPTH_STEP));
            let dist_factor =
                1u64.saturating_add((distance_from_entrance as u64).saturating_mul(DIST_STEP));
            let res_factor = resource_factor(resource);
            base.saturating_mul(dist_factor).saturating_mul(res_factor)
        }
    }
}

/// Множитель ресурса: `1 + min_depth` (ponytail: `hardness` в таблице нет,
/// `min_depth` как proxy; точные значения — BalanceConfig T10.2).
/// Rock-only (`None`) → 1; неизвестный `ResourceId` → 1 (защита).
fn resource_factor(resource: Option<ResourceId>) -> u64 {
    match resource {
        Some(rid) => match resource_by_id(rid) {
            Some(def) => 1 + def.min_depth as u64,
            None => 1,
        },
        None => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mining_shared::ids::ResourceId;

    #[test]
    fn deeper_level_higher_cost() {
        // Тот же dist/kind/resource; глубже → дороже (требование задачи).
        let r = ResourceId::new(1);
        let shallow = cell_development_cost(1, 5, CellKind::Deposit, Some(r));
        let deep = cell_development_cost(5, 5, CellKind::Deposit, Some(r));
        assert!(deep > shallow, "deeper must cost more: {deep} vs {shallow}");
    }

    #[test]
    fn farther_cell_higher_cost() {
        // Тот же depth/kind/resource; дальше от входа → дороже.
        let r = ResourceId::new(1);
        let near = cell_development_cost(3, 0, CellKind::Deposit, Some(r));
        let far = cell_development_cost(3, 10, CellKind::Deposit, Some(r));
        assert!(far > near, "farther must cost more: {far} vs {near}");
    }

    #[test]
    fn non_deposit_zero_or_max() {
        assert_eq!(cell_development_cost(5, 10, CellKind::Empty, None), 0);
        assert_eq!(cell_development_cost(5, 10, CellKind::StairsArea, None), 0);
        assert_eq!(
            cell_development_cost(5, 10, CellKind::Obstacle, None),
            u64::MAX
        );
    }

    #[test]
    fn resource_factor_grows_with_min_depth() {
        // depth/dist фиксированы; ресурс с большим min_depth дороже;
        // rock-only (None) дешевле любого ресурса (min_depth >= 1 → factor >= 2).
        let d = 3;
        let dist = 5;
        let rock = cell_development_cost(d, dist, CellKind::Deposit, None);
        let low = cell_development_cost(d, dist, CellKind::Deposit, Some(ResourceId::new(1)));
        let high = cell_development_cost(d, dist, CellKind::Deposit, Some(ResourceId::new(5)));
        assert!(high > low, "deeper-resource must cost more");
        assert!(low > rock, "resource cost > rock-only");
    }
}
