//! T3.4 — создание уровня: Go-reference генератор (5×5 чанков вокруг (0,0)),
//! стартовая область 3×3, зона спуска 3×3 и гарантия пути start→stairs.
//!
//! Источник: ai-mines-go/lua/generation/*, REQUIREMENTS.md, TASKS.md T3.4.

use mining_shared::{ids::LevelId, types::CellCoord};

use crate::generation::generator_markov::MARKOV_GEN_VERSION;
use crate::generation::go_adapter::create_level_from_go;
use crate::state::{EngineState, NewGameConfig};

/// Размер стартовой зоны и зоны спуска (квадрат `N × N`).
pub const START_AREA: usize = 3;
pub const STAIRS_AREA: usize = 3;

/// Размер уровня по глубине: `clamp(base · mult^(depth-1), max)`.
///
/// Нижняя граница 3: при `size < 3` угловой чанк зоны спуска совпадает со
/// стартовым `(0,0)` (см. `create_level`), что нарушает требование «зона спуска
/// в нецентральном чанке» (docs/game-design.md:198). `base_level_size` стоит
/// держать `>= 3`; здесь минимум enforce'ится на случай `mult < 1` или малого base.
pub fn level_size(depth: u32, base: u32, mult: f32, max: u32) -> u32 {
    let mut s = base as f64;
    for _ in 0..depth.saturating_sub(1) {
        s *= mult as f64;
    }
    let s = s.floor() as u32;
    s.min(max).max(3)
}

/// Создать уровень `level_id` в `state`: 5×5 + path/stairs.
/// Dispatch по `state.generator_version`: марковский генератор при
/// `>= MARKOV_GEN_VERSION`, иначе Go-reference (совместимость со старыми сейвами).
/// Возвращает `(start_cell, descent_cell)`.
pub fn create_level(
    state: &mut EngineState,
    level_id: LevelId,
    config: &NewGameConfig,
) -> (CellCoord, CellCoord) {
    if state.generator_version >= MARKOV_GEN_VERSION {
        crate::generation::generator_markov::create_initial_area(state, level_id, config)
    } else {
        create_level_from_go(state, level_id, config)
    }
}

#[cfg(test)]
#[allow(clippy::needless_range_loop)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use crate::generation::chunk::cell_coord;
    use crate::state::RulesConfig;
    use mining_shared::cell::{CellAccessibility, CellKind, CellVisibility};
    use mining_shared::ids::LevelId;
    use mining_shared::types::{CellCoord, ChunkCoord, Money, Tick};

    fn test_config() -> NewGameConfig {
        NewGameConfig {
            seed_phrase: "test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 100,
            balance: crate::state::BalanceConfig::default(),
            rules: RulesConfig::default(),
        }
    }

    fn empty_state() -> EngineState {
        EngineState {
            seed_phrase: "test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            rules_config: RulesConfig::default(),
            highest_unlocked_worker_level: 1,
            money: Money::new(0),
            levels: HashMap::new(),
            chunks: HashMap::new(),
            cell_index: HashMap::new(),
            next_cell_id: 0,
            workers: HashMap::new(),
            next_worker_id: 0,
            storages: HashMap::new(),
            orders: HashMap::new(),
            unlocked_resources: HashSet::new(),
            reachable_cells: HashMap::new(),
            scouted_cells: HashMap::new(),
        }
    }

    #[test]
    fn level_size_formula() {
        // base=5, mult=1.10, max=100.
        assert_eq!(level_size(1, 5, 1.10, 100), 5);
        assert_eq!(level_size(2, 5, 1.10, 100), 5); // floor(5.5)=5
        // depth=10: 5·1.1^9 ≈ 11.7 → 11.
        let v10 = level_size(10, 5, 1.10, 100);
        assert!((10..=12).contains(&v10), "depth=10 size={v10}");
        // Clamp сверху: base=5, mult=2.0, max=8 → depth=3: 5·2·2=20 → 8.
        assert_eq!(level_size(3, 5, 2.0, 8), 8);
        // Нижняя граница: depth=1 всегда ≥1.
        assert!(level_size(1, 5, 1.10, 100) >= 1);
    }

    #[test]
    fn level_one_has_start_stairs_and_path() {
        let mut state = empty_state();
        let cfg = test_config();
        let (start_cell, descent_cell) = create_level(&mut state, LevelId::new(1), &cfg);

        // 5×5 = 25 чанков.
        assert_eq!(state.chunks.len(), 25);
        // cell_index и next_cell_id.
        assert_eq!(state.cell_index.len(), 25 * 1024);
        assert_eq!(state.next_cell_id, 25 * 1024);

        // Стартовая зона в чанке (0,0): 3×3 Empty/Scouted/Reachable.
        let start_chunk = state
            .chunks
            .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
            .expect("start chunk exists");
        for dy in 0..3 {
            for dx in 0..3 {
                let c = start_chunk.cell(15 + dx, 15 + dy);
                assert_eq!(c.kind, CellKind::Empty, "start cell ({dx},{dy}) not Empty");
                assert_eq!(c.visibility, CellVisibility::Scouted);
                assert_eq!(c.accessibility, CellAccessibility::Reachable);
                assert!(c.components.is_empty());
            }
        }
        assert_eq!(start_cell, cell_coord(ChunkCoord::new(0, 0), 16, 16));

        // Зона спуска: найдём чанк с StairsArea, убедимся что не (0,0) и связный 3×3.
        let mut stairs_chunk_opt: Option<ChunkCoord> = None;
        for ((_, cc), ch) in &state.chunks {
            let has =
                (0..32).any(|ly| (0..32).any(|lx| ch.cell(lx, ly).kind == CellKind::StairsArea));
            if has {
                stairs_chunk_opt = Some(*cc);
                break;
            }
        }
        let stairs_chunk = stairs_chunk_opt.expect("stairs chunk exists");
        assert_ne!(stairs_chunk, ChunkCoord::new(0, 0));
        let sch = state.chunks.get(&(LevelId::new(1), stairs_chunk)).unwrap();
        // Связный 3×3 блок StairsArea вокруг локального центра.
        for dy in 0..3 {
            for dx in 0..3 {
                let c = sch.cell(15 + dx, 15 + dy);
                assert_eq!(c.kind, CellKind::StairsArea);
                assert_eq!(c.visibility, CellVisibility::Unknown);
                assert_eq!(c.accessibility, CellAccessibility::Unreachable);
                assert!(c.components.is_empty());
            }
        }
        // Вне блока StairsArea быть не должно.
        let mut count = 0;
        for ly in 0..32 {
            for lx in 0..32 {
                if sch.cell(lx, ly).kind == CellKind::StairsArea {
                    count += 1;
                }
            }
        }
        assert_eq!(count, 9);
        assert_eq!(descent_cell, cell_coord(stairs_chunk, 16, 16));

        // Гарантия пути: BFS 4-связности от start_cell через {Empty, Deposit, StairsArea}.
        let mut kinds: HashMap<CellCoord, CellKind> = HashMap::new();
        for ((_, _), ch) in &state.chunks {
            for ly in 0..32 {
                for lx in 0..32 {
                    let c = ch.cell(lx, ly);
                    kinds.insert(c.coord, c.kind);
                }
            }
        }
        let reachable = bfs_reachable(&kinds, start_cell);
        assert!(
            reachable.contains(&descent_cell),
            "no path from {start_cell:?} to {descent_cell:?}"
        );
    }

    fn bfs_reachable(kinds: &HashMap<CellCoord, CellKind>, start: CellCoord) -> HashSet<CellCoord> {
        let mut visited: HashSet<CellCoord> = HashSet::new();
        let mut stack = vec![start];
        while let Some(c) = stack.pop() {
            if visited.contains(&c) {
                continue;
            }
            let passable = matches!(
                kinds.get(&c),
                Some(CellKind::Empty) | Some(CellKind::Deposit) | Some(CellKind::StairsArea)
            );
            if !passable {
                continue;
            }
            visited.insert(c);
            stack.push(CellCoord::new(c.0 + 1, c.1));
            stack.push(CellCoord::new(c.0 - 1, c.1));
            stack.push(CellCoord::new(c.0, c.1 + 1));
            stack.push(CellCoord::new(c.0, c.1 - 1));
        }
        visited
    }

    #[test]
    fn descend_creates_next_level() {
        use crate::GameEngine;
        use crate::commands::EngineCommand;
        use crate::engine::GameEngineImpl;
        use crate::simulation::reachability::refresh_reachable;
        use mining_shared::cell::CellKind;
        use mining_shared::ids::LevelId;

        let mut eng = GameEngineImpl::new(test_config());
        let lvl = LevelId::new(1);
        {
            let mut s = eng.export_state();
            for ((lid, _cc), ch) in s.chunks.iter_mut() {
                if *lid != lvl {
                    continue;
                }
                for ly in 0..crate::generation::chunk::CHUNK_SIZE {
                    for lx in 0..crate::generation::chunk::CHUNK_SIZE {
                        let c = ch.cell_mut(lx, ly);
                        if c.kind == CellKind::Deposit {
                            c.kind = CellKind::Empty;
                            c.components = Vec::new();
                        }
                    }
                }
            }
            refresh_reachable(&mut s, lvl);
            eng = GameEngineImpl::from_state(s, test_config());
        }
        assert!(
            eng.export_state().levels[&lvl].stairs_reachable,
            "stairs must be reachable before descend"
        );

        let r = eng.apply(EngineCommand::DescendToLevel);
        assert!(r.ok, "DescendToLevel ok=false: {r:?}");
        assert!(r.error.is_none());

        let s = eng.export_state();
        assert!(s.levels.contains_key(&LevelId::new(2)));
        assert!(
            !s.levels[&LevelId::new(1)].is_current,
            "level 1 still current"
        );
        assert!(s.levels[&LevelId::new(2)].is_current, "level 2 not current");
        assert!(
            s.levels[&LevelId::new(2)].size >= s.levels[&LevelId::new(1)].size,
            "level size must not shrink"
        );
    }

    #[test]
    fn create_next_level_rejected_when_stairs_unreachable() {
        use crate::GameEngine;
        use crate::commands::EngineCommand;
        use crate::engine::GameEngineImpl;
        use mining_shared::errors::EngineError;
        use mining_shared::ids::LevelId;

        let mut eng = GameEngineImpl::new(test_config());
        let r = eng.apply(EngineCommand::CreateNextLevel {
            from_level_id: LevelId::new(1),
        });
        assert!(!r.ok);
        assert_eq!(r.error, Some(EngineError::StairsNotReachable));
    }
}
