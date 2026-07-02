//! Bridge `mining_generator_go` → `EngineState` chunks.

use std::collections::HashSet;

use mining_generator_go::{
    GeneratedCell, GeneratedComponent, GeneratedKind, GeneratedLevel, ensure_chunk, new_level,
    resource_id_for_slug,
};
use mining_shared::{
    cell::{CellAccessibility, CellComponent, CellKind, CellVisibility, ComponentKind},
    ids::{CellId, LevelId},
    types::{CellCoord, ChunkCoord},
};

use crate::generation::chunk::{CHUNK_SIZE, Chunk, cell_coord};
use crate::state::{CellState, EngineState, NewGameConfig};

fn generated_kind(kind: GeneratedKind) -> CellKind {
    match kind {
        GeneratedKind::Empty => CellKind::Empty,
        GeneratedKind::Obstacle => CellKind::Obstacle,
        GeneratedKind::Deposit => CellKind::Deposit,
        GeneratedKind::StairsArea => CellKind::StairsArea,
    }
}

fn component_to_engine(c: &GeneratedComponent) -> CellComponent {
    if c.is_rock {
        CellComponent {
            kind: ComponentKind::Rock,
            resource_id: None,
            initial_amount: c.initial_amount.round() as u64,
            remaining_amount: c.remaining_amount.round() as u64,
            ratio: c.ratio as f32,
        }
    } else {
        let resource_id = c
            .resource_slug
            .and_then(resource_id_for_slug)
            .expect("deposit resource slug must map to ResourceId");
        CellComponent {
            kind: ComponentKind::Resource,
            resource_id: Some(resource_id),
            initial_amount: c.initial_amount.round() as u64,
            remaining_amount: c.remaining_amount.round() as u64,
            ratio: c.ratio as f32,
        }
    }
}

fn cell_visibility_access(
    kind: CellKind,
    coord: CellCoord,
    entrance: (i32, i32),
) -> (CellVisibility, CellAccessibility) {
    let in_entrance = (coord.0 - entrance.0).abs() <= 1 && (coord.1 - entrance.1).abs() <= 1;
    if in_entrance && kind == CellKind::Empty {
        return (CellVisibility::Scouted, CellAccessibility::Reachable);
    }
    if kind == CellKind::StairsArea {
        return (CellVisibility::Unknown, CellAccessibility::Unreachable);
    }
    (CellVisibility::Unknown, CellAccessibility::Unreachable)
}

fn generated_to_cell_state(
    generated: &GeneratedCell,
    level_id: LevelId,
    id: CellId,
    entrance: (i32, i32),
) -> CellState {
    let coord = CellCoord::new(generated.x, generated.y);
    let kind = generated_kind(generated.kind);
    let (visibility, accessibility) = cell_visibility_access(kind, coord, entrance);
    CellState {
        id,
        level_id,
        coord,
        kind,
        visibility,
        accessibility,
        components: generated
            .components
            .iter()
            .map(component_to_engine)
            .collect(),
        occupied_by_worker: None,
        progress: 0,
        work_target: 0,
    }
}

fn write_chunk_from_go(
    state: &mut EngineState,
    level_id: LevelId,
    cc: ChunkCoord,
    go_level: &GeneratedLevel,
    entrance: (i32, i32),
) {
    let start_id = CellId::new(state.next_cell_id);
    let cells: [[CellState; CHUNK_SIZE]; CHUNK_SIZE] = std::array::from_fn(|ly| {
        std::array::from_fn(|lx| {
            let coord = cell_coord(cc, lx, ly);
            let id = CellId::new(start_id.get().saturating_add((ly * CHUNK_SIZE + lx) as u32));
            let key = (coord.0, coord.1);
            if let Some(generated) = go_level.cells.get(&key) {
                generated_to_cell_state(generated, level_id, id, entrance)
            } else {
                CellState {
                    id,
                    level_id,
                    coord,
                    kind: CellKind::Obstacle,
                    visibility: CellVisibility::Unknown,
                    accessibility: CellAccessibility::Unreachable,
                    components: Vec::new(),
                    occupied_by_worker: None,
                    progress: 0,
                    work_target: 0,
                }
            }
        })
    });
    let chunk = Chunk { coord: cc, cells };
    for ly in 0..CHUNK_SIZE {
        for lx in 0..CHUNK_SIZE {
            let cell = chunk.cell(lx, ly);
            state.cell_index.insert(cell.id, (level_id, cell.coord));
        }
    }
    state.chunks.insert((level_id, cc), chunk);
    state.next_cell_id = state.next_cell_id.saturating_add(1024);
}

/// Create level using Go-reference generator (5×5 initial chunks + path/stairs).
pub fn create_level_from_go(
    state: &mut EngineState,
    level_id: LevelId,
    config: &NewGameConfig,
) -> (CellCoord, CellCoord) {
    let go_level = new_level(
        &format!("level-{}", level_id.get()),
        level_id.get(),
        &config.seed_phrase,
        state.generator_version,
    );
    let entrance = go_level.entrance_cell;
    let stairs = go_level.stairs_cell;
    let mut chunk_coords: Vec<_> = go_level.generated_chunks.iter().copied().collect();
    chunk_coords.sort_by_key(|&(cx, cy)| (cx, cy));
    for (cx, cy) in chunk_coords {
        write_chunk_from_go(
            state,
            level_id,
            ChunkCoord::new(cx, cy),
            &go_level,
            entrance,
        );
    }
    (
        CellCoord::new(entrance.0, entrance.1),
        CellCoord::new(stairs.0, stairs.1),
    )
}

fn go_level_shell(state: &EngineState, level_id: LevelId) -> GeneratedLevel {
    let (entrance, stairs) = state
        .levels
        .get(&level_id)
        .map(|l| {
            (
                (l.start_cell.0, l.start_cell.1),
                (l.descent_cell.0, l.descent_cell.1),
            )
        })
        .unwrap_or(((16, 16), (0, 0)));
    let generated_chunks: HashSet<_> = state
        .chunks
        .keys()
        .filter(|(lid, _)| *lid == level_id)
        .map(|(_, cc)| (cc.0, cc.1))
        .collect();
    GeneratedLevel {
        id: String::new(),
        depth: level_id.get(),
        seed_phrase: state.seed_phrase.clone(),
        generator_version: state.generator_version,
        cells: Default::default(),
        generated_chunks,
        bounds: None,
        entrance_cell: entrance,
        stairs_cell: stairs,
        stairs_chunk: (0, 0),
    }
}

/// Lazy chunk generation — port of `chunks.ensure_chunk`.
pub fn ensure_go_chunk(state: &mut EngineState, level_id: LevelId, cc: ChunkCoord) {
    if state.chunks.contains_key(&(level_id, cc)) {
        return;
    }
    let entrance = state
        .levels
        .get(&level_id)
        .map(|l| (l.start_cell.0, l.start_cell.1))
        .unwrap_or((16, 16));
    let mut go_level = go_level_shell(state, level_id);
    ensure_chunk(&mut go_level, cc.0, cc.1);
    write_chunk_from_go(state, level_id, cc, &go_level, entrance);
}
