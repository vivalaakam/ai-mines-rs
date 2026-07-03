use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use mining_engine::{EngineQuery, GameEngine, LevelView, ReadResult, Viewport};
use mining_shared::ids::LevelId;

use crate::engine_bridge::EngineDirty;
use crate::engine_resource::EngineResource;

use super::camera::{MapCamera, effective_tile_size, map_area_width, viewport_for_window};

/// Single per-frame snapshot of the level view, computed once by
/// [`update_level_view_cache`] after commands/ticks have been applied.
/// All other systems (map render, hover, tooltip, interaction) read from
/// this cache instead of calling `engine.read(GetLevelView)` themselves.
#[derive(Resource, Default)]
pub(crate) struct LevelViewCache {
    pub(crate) view: Option<LevelView>,
    pub(crate) viewport: Viewport,
    pub(crate) tile: f32,
    pub(crate) map_width: f32,
    pub(crate) level_id: Option<LevelId>,
    /// `true` when the viewport (camera position/size) or current level
    /// changed since the previous frame's cache — used by the renderer to
    /// decide whether a rebuild is required even if engine state itself
    /// (`EngineDirty`) did not change.
    pub(crate) viewport_changed: bool,
}

pub(crate) fn update_level_view_cache(
    engine: Res<EngineResource>,
    camera: Res<MapCamera>,
    window: Query<&Window, With<PrimaryWindow>>,
    dirty: Res<EngineDirty>,
    mut cache: ResMut<LevelViewCache>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let tile = effective_tile_size(window);
    let map_width = map_area_width(window);
    // `current_level()` клонирует весь EngineState — пересчитываем только
    // когда движок менялся; уровень меняется только командами (dirty).
    let level_id = match cache.level_id {
        Some(id) if !dirty.0 => id,
        _ => engine.current_level(),
    };
    let viewport = viewport_for_window(&camera, window);

    cache.viewport_changed =
        cache.view.is_none() || viewport != cache.viewport || cache.level_id != Some(level_id);
    cache.viewport = viewport;
    cache.tile = tile;
    cache.map_width = map_width;
    cache.level_id = Some(level_id);

    // `GetLevelView` clones every visible cell's components and recomputes
    // level bounds over all chunks (~3000 cells) — expensive enough to blow
    // the frame budget if done unconditionally every frame. Only re-read the
    // engine when something that could actually change the view happened:
    // engine state changed (`dirty`), the camera/viewport or current level
    // changed, or we don't have a view yet. Between refreshes, consumers
    // keep rendering/interacting against the previous frame's cached view.
    if !dirty.0 && !cache.viewport_changed && cache.view.is_some() {
        return;
    }

    let ReadResult::LevelView(view) = engine
        .engine
        .read(EngineQuery::GetLevelView { level_id, viewport })
    else {
        return;
    };
    cache.view = Some(view);
}
