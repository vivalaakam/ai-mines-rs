//! Level progression — port of `lua/simulation/levels.lua`.

use mining_shared::{errors::EngineError, ids::LevelId};

use crate::commands::{ApplyData, ApplyResult};
use crate::generation::lazy::ensure_coverage;
use crate::generation::level::{create_level, level_size};
use crate::simulation::{reachability, visibility};
use crate::state::{EngineState, LevelState, NewGameConfig};

/// Создать следующий уровень, когда зона спуска достижима (Go `create_next_level`).
pub fn create_next_level(
    state: &mut EngineState,
    config: &NewGameConfig,
    from_level_id: LevelId,
) -> ApplyResult {
    let Some(from_level) = state.levels.get(&from_level_id).cloned() else {
        return err(EngineError::NotFound);
    };
    if !from_level.stairs_reachable {
        return err(EngineError::StairsNotReachable);
    }
    if let Some(next_id) = from_level.next_level_id {
        return ok_level(next_id, state.levels[&next_id].depth);
    }

    let next_depth = from_level.depth.saturating_add(1);
    let next_id = LevelId::new(next_depth);
    let (start_cell, descent_cell) = create_level(state, next_id, config);
    let size = level_size(
        next_depth,
        config.base_level_size,
        config.level_size_multiplier,
        config.max_level_size,
    );
    state.levels.insert(
        next_id,
        LevelState {
            id: next_id,
            depth: next_depth,
            size,
            start_cell,
            descent_cell,
            is_current: false,
            stairs_reachable: false,
            next_level_id: None,
        },
    );
    if let Some(from) = state.levels.get_mut(&from_level_id) {
        from.next_level_id = Some(next_id);
    }
    ensure_coverage(state, next_id);
    reachability::refresh_reachable(state, next_id);
    visibility::refresh_scouted(state, next_id);
    ok_level(next_id, next_depth)
}

fn ok_level(level_id: LevelId, depth: u32) -> ApplyResult {
    ApplyResult {
        ok: true,
        error: None,
        remaining_ticks: 0,
        events: Vec::new(),
        data: Some(ApplyData::LevelCreated { level_id, depth }),
    }
}

fn err(error: EngineError) -> ApplyResult {
    ApplyResult {
        ok: false,
        error: Some(error),
        remaining_ticks: 0,
        events: Vec::new(),
        data: None,
    }
}
