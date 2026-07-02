//! T3.6 — видимость уровня: разведка (scouted) в радиусе 5 от reachable.
//!
//! Источник: docs/SYSTEM.md §6, docs/game-design.md:243, TASKS.md T3.6.
//!
//! Метрика радиуса — Chebyshev: для каждой reachable-клетки (x,y) в множество
//! попадают все (x+dx, y+dy) где dx,dy ∈ [-SCOUT_RADIUS, SCOUT_RADIUS]
//! (квадрат (2·SCOUT_RADIUS+1)²). Спека «радиус 5 клеток» не фиксирует
//! метрику; выбор Chebyshev даёт квадратную область разведки и совпадает с
//! интуитивным «радиусом клетки» в тайловых мирах.
//!
//! Хранятся ВСЕ координаты из радиуса, включая несгенерированные чанки — для
//! корректности `GetScoutedArea` и будущей ленивой догенерации (T3.7).
//! Видимость накапливается: при расширении reachable старые scouted-клетки
//! не сбрасываются в Unknown (ponytail; спека молчит о сжатии видимости).
//!
//! ponytail: полный пересчёт множества при каждом refresh; накопление
//! видимости в чанках — проставляем Scouted поверх ранее разведанного.

use std::collections::HashSet;

use mining_shared::{cell::CellVisibility, ids::LevelId, types::CellCoord};

use crate::generation::chunk::{chunk_of, local_of};
use crate::state::EngineState;

/// Радиус разведки в клетках (Chebyshev). Спека: SYSTEM.md §6.
pub const SCOUT_RADIUS: i32 = 5;

/// Вычислить множество разведанных клеток уровня `level_id` — объединение
/// Chebyshev-квадратов радиуса `SCOUT_RADIUS` вокруг каждой reachable-клетки.
///
/// Возвращает пустое множество, если для уровня нет reachable-клеток.
/// Координаты строятся через `saturating_add`/`saturating_sub` (defense-in-depth
/// от переполнения i32; ponytail: потолок i32, реальные координаты ±~1600).
pub fn compute_scouted(state: &EngineState, level_id: LevelId) -> HashSet<CellCoord> {
    let reachable = match state.reachable_cells.get(&level_id) {
        Some(r) => r,
        None => return HashSet::new(),
    };
    let mut out: HashSet<CellCoord> = HashSet::new();
    for &c in reachable {
        let x0 = c.0.saturating_sub(SCOUT_RADIUS);
        let y0 = c.1.saturating_sub(SCOUT_RADIUS);
        let x1 = c.0.saturating_add(SCOUT_RADIUS);
        let y1 = c.1.saturating_add(SCOUT_RADIUS);
        for dy in y0..=y1 {
            for dx in x0..=x1 {
                out.insert(CellCoord::new(dx, dy));
            }
        }
    }
    out
}

/// Пересчитать и сохранить множество разведанных клеток уровня `level_id` в
/// `state.scouted_cells`, затем проставить `CellVisibility::Scouted` для
/// координат множества в уже сгенерированных чанках.
///
/// Несгенерированные чанки пропускаются (догенерация — T3.7). Не сбрасывает
/// выпавшие из пересчёта клетки в Unknown (видимость накапливается).
pub fn refresh_scouted(state: &mut EngineState, level_id: LevelId) {
    let set = compute_scouted(state, level_id);
    for &coord in &set {
        let cc = chunk_of(coord);
        let (lx, ly) = local_of(coord);
        if let Some(chunk) = state.chunks.get_mut(&(level_id, cc)) {
            chunk.cell_mut(lx, ly).visibility = CellVisibility::Scouted;
        }
    }
    state.scouted_cells.insert(level_id, set);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameEngine;
    use crate::engine::GameEngineImpl;
    use mining_shared::cell::CellVisibility;

    fn test_config() -> crate::state::NewGameConfig {
        crate::state::NewGameConfig {
            seed_phrase: "test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 100,
            allow_worker_reassignment_during_shift: true,
            balance: crate::state::BalanceConfig::default(),
        }
    }

    #[test]
    fn compute_scouted_chebyshev_shape() {
        // Форма радиуса — Chebyshev: квадрат 11×11 вокруг единственной
        // reachable-клетки. Берём состояние после new() (уровень 1 имеет
        // reachable), фильтруем до одной reachable-клетки и проверяем углы.
        let eng = GameEngineImpl::new(test_config());
        let mut s = eng.export_state();
        let lvl = LevelId::new(1);
        let start = s.levels[&lvl].start_cell;

        // Оставляем ровно одну reachable-клетку (start), чтобы форма была
        // детерминированным квадратом вокруг неё.
        let single = HashSet::from([start]);
        s.reachable_cells.insert(lvl, single);

        let scouted = compute_scouted(&s, lvl);

        // Углы Chebyshev-квадрата радиуса 5.
        assert!(scouted.contains(&start), "center must be scouted");
        assert!(
            scouted.contains(&CellCoord::new(
                start.0 + SCOUT_RADIUS,
                start.1 + SCOUT_RADIUS
            )),
            "++ corner must be scouted"
        );
        assert!(
            scouted.contains(&CellCoord::new(
                start.0 - SCOUT_RADIUS,
                start.1 - SCOUT_RADIUS
            )),
            "-- corner must be scouted"
        );
        // За пределами радиуса — не входит.
        assert!(
            !scouted.contains(&CellCoord::new(start.0 + SCOUT_RADIUS + 1, start.1)),
            "radius+1 must NOT be scouted"
        );
    }

    #[test]
    fn fresh_level_scouts_around_start() {
        // new() вызывает refresh_scouted для уровня 1: scouted непусто,
        // содержит start и клетку на расстоянии 5, start имеет visibility
        // == Scouted в сгенерированном чанке, GetScoutedArea непустой.
        let eng = GameEngineImpl::new(test_config());
        let s = eng.export_state();
        let lvl = LevelId::new(1);
        let start = s.levels[&lvl].start_cell;

        let scouted = s
            .scouted_cells
            .get(&lvl)
            .expect("scouted computed on new()");
        assert!(!scouted.is_empty(), "scouted set non-empty");
        assert!(scouted.contains(&start), "start must be scouted");
        assert!(
            scouted.contains(&CellCoord::new(start.0 + SCOUT_RADIUS, start.1)),
            "cell at radius 5 along x must be scouted"
        );

        // visibility == Scouted для start_cell в сгенерированном чанке.
        let cc = chunk_of(start);
        let (lx, ly) = local_of(start);
        let chunk = s.chunks.get(&(lvl, cc)).expect("start chunk generated");
        assert_eq!(
            chunk.cell(lx, ly).visibility,
            CellVisibility::Scouted,
            "start cell visibility must be Scouted"
        );

        // GetScoutedArea query возвращает непустое множество.
        use crate::queries::{EngineQuery, ReadResult};
        let res = eng.read(EngineQuery::GetScoutedArea { level_id: lvl });
        match res {
            ReadResult::ScoutedArea(v) => assert!(!v.is_empty(), "GetScoutedArea non-empty"),
            _ => panic!("expected ScoutedArea"),
        }
    }
}
