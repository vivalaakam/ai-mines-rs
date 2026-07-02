//! T3.2 — модель чанка и индексация CellCoord ↔ (ChunkCoord, local).
//!
//! Источник: docs/engine-api.md, TASKS.md T3.2.
//!
//! Чанк — источник истины по клеткам уровня: `{ coord, cells: [[CellState; 32]; 32] }`.
//! Индексация `cells[ly][lx]` (y-внешний, x-внутренний) — зафиксирована единообразно
//! во всём крейте. Координаты чанка вычисляются через **евклидово** деление
//! (`div_euclid`/`rem_euclid`), чтобы отрицательные координаты клетки давали
//! корректный чанк и локальный индекс без ветвлений.

use mining_shared::{
    cell::{CellAccessibility, CellKind, CellVisibility},
    ids::{CellId, LevelId},
    types::{CellCoord, ChunkCoord},
};

use crate::state::CellState;

/// Размер чанка по каждой оси (32×32 клетки).
pub const CHUNK_SIZE: usize = 32;

/// Чанк 32×32 клетки. Источник истины по клеткам уровня.
///
/// Порядок индексации: `cells[ly][lx]` (y-внешний, x-внутренний). Все
/// аксессоры (`cell`/`cell_mut`) и генерация (`empty`) используют один порядок.
#[derive(Clone, Debug)]
pub struct Chunk {
    pub coord: ChunkCoord,
    pub cells: [[CellState; CHUNK_SIZE]; CHUNK_SIZE],
}

/// Вычислить координату чанка для глобальной координаты клетки (евклидово деление).
pub fn chunk_of(coord: CellCoord) -> ChunkCoord {
    ChunkCoord(
        coord.0.div_euclid(CHUNK_SIZE as i32),
        coord.1.div_euclid(CHUNK_SIZE as i32),
    )
}

/// Локальный индекс клетки внутри чанка (евклидов остаток), `(lx, ly)`.
pub fn local_of(coord: CellCoord) -> (usize, usize) {
    (
        coord.0.rem_euclid(CHUNK_SIZE as i32) as usize,
        coord.1.rem_euclid(CHUNK_SIZE as i32) as usize,
    )
}

/// Глобальная координата клетки по чанку и локальному индексу `(lx, ly)`.
pub fn cell_coord(chunk: ChunkCoord, lx: usize, ly: usize) -> CellCoord {
    CellCoord::new(
        chunk.0 * CHUNK_SIZE as i32 + lx as i32,
        chunk.1 * CHUNK_SIZE as i32 + ly as i32,
    )
}

impl Chunk {
    /// Создать пустой чанк 32×32. Все клетки `Empty`/`Unknown`/`Unreachable`,
    /// без компонентов, `progress=0`, `work_target=0`. `id` назначаются
    /// последовательно от `start_id`: `start_id + (ly*32 + lx)` (порядок
    /// индексации `cells[ly][lx]`).
    pub fn empty(level_id: LevelId, coord: ChunkCoord, start_id: CellId) -> Self {
        // Индексация: cells[ly][lx] (y-внешний, x-внутренний).
        let cells: [[CellState; CHUNK_SIZE]; CHUNK_SIZE] = std::array::from_fn(|ly| {
            std::array::from_fn(|lx| {
                let id = CellId::new(start_id.get().saturating_add((ly * CHUNK_SIZE + lx) as u32));
                CellState {
                    id,
                    level_id,
                    coord: cell_coord(coord, lx, ly),
                    kind: CellKind::Empty,
                    visibility: CellVisibility::Unknown,
                    accessibility: CellAccessibility::Unreachable,
                    components: Vec::new(),
                    occupied_by_worker: None,
                    progress: 0,
                    work_target: 0,
                }
            })
        });
        Self { coord, cells }
    }

    /// Ссылка на клетку по локальному индексу `(lx, ly)`. Bounds-checked.
    pub fn cell(&self, lx: usize, ly: usize) -> &CellState {
        &self.cells[ly][lx]
    }

    /// Мутабельная ссылка на клетку по локальному индексу `(lx, ly)`. Bounds-checked.
    pub fn cell_mut(&mut self, lx: usize, ly: usize) -> &mut CellState {
        &mut self.cells[ly][lx]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexing_roundtrip() {
        // Включает 0,0 / 31,31 / 32,0 / -1,-1 / -32,-1 / 100,-100.
        let coords = [
            CellCoord::new(0, 0),
            CellCoord::new(31, 31),
            CellCoord::new(32, 0),
            CellCoord::new(-1, -1),
            CellCoord::new(-32, -1),
            CellCoord::new(100, -100),
            CellCoord::new(0, 32),
            CellCoord::new(-33, -33),
        ];
        for c in coords {
            let ch = chunk_of(c);
            let (lx, ly) = local_of(c);
            assert_eq!(cell_coord(ch, lx, ly), c, "roundtrip failed for {:?}", c);
            assert!(
                lx < CHUNK_SIZE && ly < CHUNK_SIZE,
                "local out of bounds for {:?}",
                c
            );
        }
    }

    #[test]
    fn negative_euclidean() {
        // (-1,-1) → чанк (-1,-1), local (31,31).
        let c = CellCoord::new(-1, -1);
        assert_eq!(chunk_of(c), ChunkCoord::new(-1, -1));
        assert_eq!(local_of(c), (31, 31));

        // (-32,0) → чанк (-1,0), local (0,0).
        let c = CellCoord::new(-32, 0);
        assert_eq!(chunk_of(c), ChunkCoord::new(-1, 0));
        assert_eq!(local_of(c), (0, 0));
    }

    #[test]
    fn chunk_empty_dimensions_and_defaults() {
        let chunk = Chunk::empty(LevelId::new(1), ChunkCoord::new(0, 0), CellId::new(0));
        // Размеры.
        assert_eq!(chunk.cells.len(), CHUNK_SIZE);
        assert!(chunk.cells.iter().all(|row| row.len() == CHUNK_SIZE));

        // Дефолты и уникальные монотонные id.
        let mut seen_ids = std::collections::HashSet::new();
        let mut prev: u32 = 0;
        for ly in 0..CHUNK_SIZE {
            for lx in 0..CHUNK_SIZE {
                let c = chunk.cell(lx, ly);
                assert_eq!(c.kind, CellKind::Empty);
                assert_eq!(c.visibility, CellVisibility::Unknown);
                assert_eq!(c.accessibility, CellAccessibility::Unreachable);
                assert!(c.components.is_empty());
                assert_eq!(c.progress, 0);
                assert_eq!(c.work_target, 0);
                assert_eq!(c.occupied_by_worker, None);
                assert_eq!(c.level_id, LevelId::new(1));
                assert_eq!(c.coord, cell_coord(ChunkCoord::new(0, 0), lx, ly));
                let id = c.id.get();
                assert!(seen_ids.insert(id), "duplicate id {}", id);
                if !(lx == 0 && ly == 0) {
                    assert!(id > prev, "non-monotonic id at ({},{})", lx, ly);
                }
                prev = id;
            }
        }
        // Всего 1024 уникальных id.
        assert_eq!(seen_ids.len(), CHUNK_SIZE * CHUNK_SIZE);
    }
}
