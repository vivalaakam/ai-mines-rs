//! Доступ к CellState по (LevelId, CellCoord) через chunk-индекс.
//!
//! ponytail: вынесен из дубликатов в `workers/assignment.rs` и
//! `simulation/mining.rs` — единая точка O(1)-доступа по координате.

use mining_shared::{ids::LevelId, types::CellCoord};

use crate::generation::chunk::{chunk_of, local_of};
use crate::state::{CellState, EngineState};

/// Клетка по координате на уровне (через чанк), иммутабельно.
pub fn cell_by_coord(state: &EngineState, level: LevelId, coord: CellCoord) -> Option<&CellState> {
    let (lx, ly) = local_of(coord);
    state
        .chunks
        .get(&(level, chunk_of(coord)))
        .map(|ch| ch.cell(lx, ly))
}

/// Клетка по координате на уровне, мутабельно.
pub fn cell_by_coord_mut(
    state: &mut EngineState,
    level: LevelId,
    coord: CellCoord,
) -> Option<&mut CellState> {
    let (lx, ly) = local_of(coord);
    state
        .chunks
        .get_mut(&(level, chunk_of(coord)))
        .map(|ch| ch.cell_mut(lx, ly))
}
