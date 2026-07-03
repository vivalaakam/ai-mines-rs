use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use mining_engine::{GameEngine, Viewport};
use mining_shared::types::CellCoord;

use crate::engine_resource::EngineResource;

pub(crate) const TILE_SIZE: f32 = 24.0;
pub(crate) const SIDEBAR_WIDTH: f32 = 300.0;
/// Go `render.MapWidth` at reference resolution (1280 - sidebar).
pub(crate) const REF_MAP_WIDTH: f32 = 980.0;
/// Extra tiles of viewport requested beyond the visible area, so map
/// rebuilds happen off-screen when the camera scrolls.
pub(crate) const VIEWPORT_MARGIN_TILES: i32 = 10;

pub(crate) fn map_area_width(window: &Window) -> f32 {
    (window.width() - SIDEBAR_WIDTH).max(REF_MAP_WIDTH * 0.5)
}

/// Pixel size of one cell on screen — scales with map column width like Go's canvas scale.
pub(crate) fn effective_tile_size(window: &Window) -> f32 {
    map_area_width(window) / (REF_MAP_WIDTH / TILE_SIZE)
}

pub(crate) fn cell_world_pos(coord: CellCoord, tile: f32) -> Vec3 {
    Vec3::new(
        coord.x() as f32 * tile + tile * 0.5,
        -(coord.y() as f32 * tile + tile * 0.5),
        0.0,
    )
}

pub(crate) fn cursor_to_cell(
    cursor: Vec2,
    camera: &MapCamera,
    _window: &Window,
    tile: f32,
) -> CellCoord {
    let world_x = cursor.x + camera.x;
    let world_y = -cursor.y - camera.y;
    // Спрайт клетки (см. cell_world_pos) покрывает мир [c*tile, (c+1)*tile),
    // поэтому обратное преобразование — floor без сдвига на пол-тайла.
    CellCoord::new(
        (world_x / tile).floor() as i32,
        (-world_y / tile).floor() as i32,
    )
}

pub(crate) fn viewport_for_window(camera: &MapCamera, window: &Window) -> Viewport {
    let tile = effective_tile_size(window);
    let map_w = map_area_width(window);
    let w = ((map_w / tile).ceil() as u32).clamp(20, 80);
    let h = ((window.height() / tile).ceil() as u32).clamp(15, 60);
    Viewport {
        x: (camera.x / tile).floor() as i32 - VIEWPORT_MARGIN_TILES,
        y: (camera.y / tile).floor() as i32 - VIEWPORT_MARGIN_TILES,
        width: w + (2 * VIEWPORT_MARGIN_TILES) as u32,
        height: h + (2 * VIEWPORT_MARGIN_TILES) as u32,
    }
}

#[derive(Resource, Default, Clone, Copy)]
pub(crate) struct MapCamera {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

pub(crate) fn center_camera_on_start(
    mut camera: ResMut<MapCamera>,
    engine: Res<EngineResource>,
    window: Query<&Window, With<PrimaryWindow>>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let tile = effective_tile_size(window);
    let map_w = map_area_width(window);
    let level_id = engine.current_level();
    let state = engine.export_state();
    let Some(level) = state.levels.get(&level_id) else {
        return;
    };
    let start = level.start_cell;
    camera.x = start.x() as f32 * tile - map_w * 0.5 + tile * 0.5;
    camera.y = start.y() as f32 * tile - window.height() * 0.5 + tile * 0.5;
    camera.x = camera.x.max(0.0);
    camera.y = camera.y.max(0.0);
}

pub(crate) fn camera_controls(
    keyboard: Option<Res<ButtonInput<KeyCode>>>,
    mut camera: ResMut<MapCamera>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut cam: Query<&mut Transform, With<Camera2d>>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let speed = 360.0;
    if let Some(keyboard) = keyboard {
        let dt = 1.0 / 60.0;
        if keyboard.pressed(KeyCode::ArrowLeft) || keyboard.pressed(KeyCode::KeyA) {
            camera.x -= speed * dt;
        }
        if keyboard.pressed(KeyCode::ArrowRight) || keyboard.pressed(KeyCode::KeyE) {
            camera.x += speed * dt;
        }
        if keyboard.pressed(KeyCode::ArrowUp) || keyboard.pressed(KeyCode::KeyW) {
            camera.y -= speed * dt;
        }
        if keyboard.pressed(KeyCode::ArrowDown) || keyboard.pressed(KeyCode::KeyS) {
            camera.y += speed * dt;
        }
    }

    clamp_camera(&mut camera, window);
    if let Ok(mut transform) = cam.single_mut() {
        transform.translation = Vec3::new(
            camera.x + window.width() * 0.5,
            -(camera.y + window.height() * 0.5),
            0.0,
        );
    }
}

pub(crate) fn clamp_camera(camera: &mut MapCamera, window: &Window) {
    let map_w = map_area_width(window);
    camera.x = camera.x.max(0.0);
    camera.y = camera.y.max(0.0);
    let max_x = 256.0 * effective_tile_size(window) - map_w;
    let max_y = 256.0 * effective_tile_size(window) - window.height();
    if max_x > 0.0 {
        camera.x = camera.x.min(max_x);
    }
    if max_y > 0.0 {
        camera.y = camera.y.min(max_y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_to_cell_roundtrip() {
        let tile = 32.0;
        let camera = MapCamera { x: 120.0, y: 80.0 };
        let eps = 0.01;
        for coord in [
            CellCoord::new(5, 10),
            CellCoord::new(0, 0),
            CellCoord::new(40, 25),
        ] {
            // Любая точка внутри клетки (не только центр) должна резолвиться в неё:
            // спрайт покрывает мир [c*tile, (c+1)*tile) по x и (-(c+1)*tile, -c*tile] по y.
            for (fx, fy) in [
                (0.5, 0.5),
                (eps, eps),
                (1.0 - eps, 1.0 - eps),
                (eps, 1.0 - eps),
            ] {
                let world_x = (coord.x() as f32 + fx) * tile;
                let world_y = -((coord.y() as f32 + fy) * tile);
                let cursor = Vec2::new(world_x - camera.x, -world_y - camera.y);
                let world_x2 = cursor.x + camera.x;
                let world_y2 = -cursor.y - camera.y;
                let back = CellCoord::new(
                    (world_x2 / tile).floor() as i32,
                    (-world_y2 / tile).floor() as i32,
                );
                assert_eq!(back, coord, "offset ({fx}, {fy})");
            }
        }
    }
}
