//! T3.5 — достижимость уровня: BFS от входа по проходимым клеткам.
//!
//! Источник: docs/game-design.md, REQUIREMENTS.md, TASKS.md T3.5.
//!
//! Проходимы `Empty` и `StairsArea` (пустая область спуска). `Deposit` не
//! проходим до разработки (становится `Empty` после выработки, T4.4);
//! `Obstacle` неразрушаем. BFS 4-связности от `LevelState::start_cell` по
//! сгенерированным чанкам уровня.
//!
//! ponytail: полный пересчёт BFS при каждом изменении (O(клеток уровня)).
//! Инкрементальное обновление — если проявится стоимость при частых develop (T4.4).

use std::collections::{HashSet, VecDeque};

use mining_shared::{cell::CellKind, ids::LevelId, types::CellCoord};

use crate::generation::chunk::{chunk_of, local_of};
use crate::state::{CellState, EngineState};

/// Проходима ли клетка для BFS достижимости (`Empty` или `StairsArea`).
fn is_passable(c: &CellState) -> bool {
    matches!(c.kind, CellKind::Empty | CellKind::StairsArea)
}

/// Ссылка на клетку по глобальной координате, если её чанк сгенерирован на уровне.
fn cell_at(state: &EngineState, level: LevelId, coord: CellCoord) -> Option<&CellState> {
    let cc = chunk_of(coord);
    let (lx, ly) = local_of(coord);
    state.chunks.get(&(level, cc)).map(|ch| ch.cell(lx, ly))
}

/// Вычислить множество достижимых клеток уровня `level_id` BFS от входа.
///
/// Возвращает пустое множество, если уровень отсутствует в `state.levels` или
/// стартовая клетка не проходима.
pub fn compute_reachable(state: &EngineState, level_id: LevelId) -> HashSet<CellCoord> {
    let start = match state.levels.get(&level_id) {
        Some(l) => l.start_cell,
        None => return HashSet::new(),
    };
    let mut visited: HashSet<CellCoord> = HashSet::new();
    let mut queue: VecDeque<CellCoord> = match cell_at(state, level_id, start) {
        Some(c) if is_passable(c) => {
            visited.insert(start);
            VecDeque::from([start])
        }
        _ => return visited,
    };
    while let Some(c) = queue.pop_front() {
        for n in [
            CellCoord::new(c.0 + 1, c.1),
            CellCoord::new(c.0 - 1, c.1),
            CellCoord::new(c.0, c.1 + 1),
            CellCoord::new(c.0, c.1 - 1),
        ] {
            if visited.contains(&n) {
                continue;
            }
            if let Some(cell) = cell_at(state, level_id, n)
                && is_passable(cell)
            {
                visited.insert(n);
                queue.push_back(n);
            }
        }
    }
    visited
}

/// Пересчитать и сохранить достижимость уровня `level_id` в `state`.
pub fn refresh_reachable(state: &mut EngineState, level_id: LevelId) {
    let set = compute_reachable(state, level_id);
    state.reachable_cells.insert(level_id, set);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameEngine;
    use crate::engine::GameEngineImpl;
    use mining_shared::cell::ComponentKind;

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
    fn fresh_level_reachable_excludes_stairs() {
        // new() создаёт уровень 1 и считает достижимость.
        let eng = GameEngineImpl::new(test_config());
        let s = eng.export_state();
        let lvl = mining_shared::ids::LevelId::new(1);
        let start = s.levels[&lvl].start_cell;
        let stairs = s.levels[&lvl].descent_cell;

        let r = s
            .reachable_cells
            .get(&lvl)
            .expect("reachable computed on new()");
        assert!(r.contains(&start), "start must be reachable");
        // Коридор к спуску — Deposit (не проходим), значит спуск не достижим.
        assert!(
            !r.contains(&stairs),
            "stairs must NOT be reachable before developing corridor"
        );
        // Все достижимые клетки проходимы.
        for c in r {
            let cell = cell_at(&s, lvl, *c).expect("reachable cell exists");
            assert!(is_passable(cell), "non-passable reachable cell {c:?}");
        }
        // Хотя бы стартовая область 3×3.
        assert!(
            r.len() >= 9,
            "at least start 3x3 reachable, got {}",
            r.len()
        );
    }

    #[test]
    #[allow(clippy::needless_range_loop)]
    fn developing_corridor_opens_stairs_void() {
        // Раскрытие связных пустот: после «разработки» коридора (rock-only
        // Deposit → Empty) зона спуска (StairsArea) становится достижимой.
        let eng = GameEngineImpl::new(test_config());
        let mut s = eng.export_state();
        let lvl = mining_shared::ids::LevelId::new(1);
        let stairs = s.levels[&lvl].descent_cell;

        assert!(!compute_reachable(&s, lvl).contains(&stairs));

        // «Разрабатываем» все rock-only Deposit-клетки коридора → Empty.
        for ((lid, _cc), ch) in s.chunks.iter_mut() {
            if *lid != lvl {
                continue;
            }
            for ly in 0..crate::generation::chunk::CHUNK_SIZE {
                for lx in 0..crate::generation::chunk::CHUNK_SIZE {
                    let c = ch.cell_mut(lx, ly);
                    if c.kind == CellKind::Deposit
                        && c.components.len() == 1
                        && c.components[0].kind == ComponentKind::Rock
                    {
                        c.kind = CellKind::Empty;
                        c.components = Vec::new();
                    }
                }
            }
        }

        refresh_reachable(&mut s, lvl);
        let r = s.reachable_cells.get(&lvl).expect("refreshed");
        assert!(
            r.contains(&stairs),
            "stairs must be reachable after clearing corridor"
        );
    }

    #[test]
    fn get_reachable_query_returns_set() {
        use crate::queries::{EngineQuery, ReadResult};
        let eng = GameEngineImpl::new(test_config());
        let res = eng.read(EngineQuery::GetReachableCells {
            level_id: mining_shared::ids::LevelId::new(1),
        });
        match res {
            ReadResult::ReachableCells(v) => assert!(!v.is_empty(), "reachable query empty"),
            _ => panic!("expected ReachableCells"),
        }
    }
}
