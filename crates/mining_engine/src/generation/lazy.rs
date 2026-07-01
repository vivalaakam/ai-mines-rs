//! T3.7 — ленивая догенерация чанков: бесконечная карта.
//!
//! Источник: REQUIREMENTS.md:67,89; docs/game-design.md:189,247-248; TASKS.md T3.7.
//!
//! Карта БЕСКОНЕЧНАЯ: `size × size` (`create_level`, T3.4) — только стартовая
//! область. `reachable`/`scouted` могут выходить за уже сгенерированные чанки.
//! Engine обязан догенерировать все чанки, нужные для покрытия текущей
//! достижимой пустой области и зоны разведки.
//!
//! `ensure_coverage` крутит цикл до фикспойнта:
//!   refresh_reachable → refresh_scouted → ensure_chunks_for_coords → повтор.
//! Фикспойнт = 0 новых чанков за итерацию (все scouted coords покрыты).
//!
//! ponytail: полный пересчёт BFS/scouted на каждой итерации (O(клеток уровня));
//! лимит `MAX_ITERS` как защита от бесконечного цикла (большая связная пустота
//! расширяет reachable бесконечно). Реальный MVP сходится за 1-2 итерации.
//! Инкрементальная модель — T4.4+.

use std::collections::BTreeSet;

use mining_shared::{
    ids::{CellId, LevelId},
    types::{CellCoord, ChunkCoord},
};

use crate::generation::chunk::{CHUNK_SIZE, chunk_of};
use crate::generation::generator::generate_chunk;
use crate::state::EngineState;

/// Защита от бесконечного цикла покрытия (ponytail: MVP сходится за 1-2).
const MAX_ITERS: usize = 16;

/// Догенерировать чанки для перечисленных координат, если их чанк ещё не
/// сгенерирован на уровне. Возвращает число созданных чанков.
///
/// Уникальные `ChunkCoord` собираются в `BTreeSet` для детерминированного
/// порядка назначения `CellId` (паттерн чанка от `start_id` не зависит —
/// REQUIREMENTS.md:101 — но `CellId` должны быть монотонны и воспроизводимы).
/// Существующие чанки не пересоздаются (`contains_key`-проверка).
pub fn ensure_chunks_for_coords(
    state: &mut EngineState,
    level_id: LevelId,
    coords: impl IntoIterator<Item = CellCoord>,
) -> usize {
    let mut to_gen: BTreeSet<ChunkCoord> = BTreeSet::new();
    for c in coords {
        let cc = chunk_of(c);
        if !state.chunks.contains_key(&(level_id, cc)) {
            to_gen.insert(cc);
        }
    }
    let mut created = 0;
    for cc in to_gen {
        let start_id = CellId::new(state.next_cell_id);
        let chunk = generate_chunk(
            &state.seed_phrase,
            level_id,
            cc,
            state.generator_version,
            start_id,
        );
        // Заполнение cell_index для всех 1024 клеток чанка.
        for ly in 0..CHUNK_SIZE {
            for lx in 0..CHUNK_SIZE {
                let cell = chunk.cell(lx, ly);
                state.cell_index.insert(cell.id, (level_id, cell.coord));
            }
        }
        state.chunks.insert((level_id, cc), chunk);
        state.next_cell_id = state.next_cell_id.saturating_add(1024);
        created += 1;
    }
    created
}

/// Догенерировать чанки до полного покрытия достижимости и разведки уровня
/// `level_id`. Цикл `refresh_reachable → refresh_scouted → ensure_chunks`,
/// пока не будет создано 0 новых чанков (фикспойнт) или не исчерпается
/// `MAX_ITERS`.
///
/// Требует, чтобы `state.levels` уже содержал `LevelState` для `level_id`
/// (`refresh_reachable` читает `start_cell` оттуда).
pub fn ensure_coverage(state: &mut EngineState, level_id: LevelId) {
    for _ in 0..MAX_ITERS {
        crate::simulation::reachability::refresh_reachable(state, level_id);
        crate::simulation::visibility::refresh_scouted(state, level_id);
        let scouted = state
            .scouted_cells
            .get(&level_id)
            .cloned()
            .unwrap_or_default();
        let n = ensure_chunks_for_coords(state, level_id, scouted.iter().copied());
        if n == 0 {
            return;
        }
    }
    // ponytail: не сошёлось за MAX_ITERS — большая связная пустота расширяет
    // reachable бесконечно. Защита: молча остановиться; реальный MVP сходится
    // за 1-2 итерации. Инкрементальная модель — T4.4+.
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::{
        cell::{CellAccessibility, CellKind, CellVisibility},
        ids::LevelId,
        types::{CellCoord, ChunkCoord, Money, Tick},
    };

    use crate::state::{EngineState, GamePhase, LevelState};

    fn empty_state() -> EngineState {
        EngineState {
            seed_phrase: "test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            phase: GamePhase::default(),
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
    fn ensure_chunks_for_coords_generates_missing() {
        let mut state = empty_state();
        let lvl = LevelId::new(1);
        state.levels.insert(
            lvl,
            LevelState {
                id: lvl,
                size: 1,
                start_cell: CellCoord::new(0, 0),
                descent_cell: CellCoord::new(0, 0),
                is_current: true,
            },
        );

        // (40, 0) лежит в чанке (1, 0): chunk_of(40) = 1.
        let n = ensure_chunks_for_coords(&mut state, lvl, [CellCoord::new(40, 0)]);
        assert_eq!(n, 1);
        assert!(state.chunks.contains_key(&(lvl, ChunkCoord::new(1, 0))));
        assert_eq!(state.cell_index.len(), 1024);
        assert_eq!(state.next_cell_id, 1024);

        // Повторный вызов с той же координатой — не пересоздаёт.
        let n2 = ensure_chunks_for_coords(&mut state, lvl, [CellCoord::new(40, 0)]);
        assert_eq!(n2, 0);
        assert_eq!(state.cell_index.len(), 1024);
        assert_eq!(state.next_cell_id, 1024);
    }

    #[test]
    fn ensure_coverage_generates_border_chunk() {
        // Пересечение границы чанка → догенерация: единственная проходимая
        // клетка у края чанка (0,0); scouted радиус 5 → требует чанк (1,0).
        let mut state = empty_state();
        let lvl = LevelId::new(1);

        // Предсгенерируем чанк (0,0) напрямую.
        let chunk = generate_chunk("test", lvl, ChunkCoord::new(0, 0), 1, CellId::new(0));
        for ly in 0..CHUNK_SIZE {
            for lx in 0..CHUNK_SIZE {
                let cell = chunk.cell(lx, ly);
                state.cell_index.insert(cell.id, (lvl, cell.coord));
            }
        }
        state.chunks.insert((lvl, ChunkCoord::new(0, 0)), chunk);
        state.next_cell_id = 1024;

        // Клетка у края чанка (0,0): глобальная (31, 16) = cell_coord((0,0),31,16).
        let edge = crate::generation::chunk::cell_coord(ChunkCoord::new(0, 0), 31, 16);
        {
            let ch = state.chunks.get_mut(&(lvl, ChunkCoord::new(0, 0))).unwrap();
            let c = ch.cell_mut(31, 16);
            c.kind = CellKind::Empty;
            c.components = Vec::new();
            c.visibility = CellVisibility::Scouted;
            c.accessibility = CellAccessibility::Reachable;
        }

        state.levels.insert(
            lvl,
            LevelState {
                id: lvl,
                size: 1,
                start_cell: edge,
                descent_cell: CellCoord::new(0, 0),
                is_current: true,
            },
        );

        ensure_coverage(&mut state, lvl);

        // Соседний чанк (1,0) догенерирован: scouted радиус 5 от (31,16) →
        // (36,16) → chunk_of(36) = 1 → чанк (1,0).
        assert!(
            state.chunks.contains_key(&(lvl, ChunkCoord::new(1, 0))),
            "border chunk (1,0) must be generated after coverage"
        );

        // Инвариант полного покрытия: все scouted coords лежат в сгенерированных чанках.
        let scouted = state.scouted_cells.get(&lvl).cloned().unwrap_or_default();
        for c in &scouted {
            assert!(
                state.chunks.contains_key(&(lvl, chunk_of(*c))),
                "uncovered scouted coord {c:?}"
            );
        }
    }
}
