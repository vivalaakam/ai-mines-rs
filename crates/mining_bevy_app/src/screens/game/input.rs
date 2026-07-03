use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use mining_engine::{EngineCommand, LevelView};
use mining_shared::{ids::WorkerId, types::CellCoord};

use crate::engine_bridge::EngineCommandEvent;
use crate::engine_resource::EngineResource;

use super::cache::LevelViewCache;
use super::camera::{MapCamera, SIDEBAR_WIDTH, clamp_camera, cursor_to_cell, effective_tile_size};
use super::map::{deposit_at_cell, placement_cell_at, worker_on_cell};
use super::merge_modal::MergeModalRoot;

const CLICK_MOVE_THRESHOLD_SQ: f32 = 36.0;

#[derive(Clone, Copy)]
pub(crate) struct PendingMerge {
    pub(crate) worker_a: WorkerId,
    pub(crate) worker_b: WorkerId,
    pub(crate) level: u32,
}

#[derive(Resource, Default)]
pub(crate) struct MapInputState {
    pub(crate) selected_worker: Option<WorkerId>,
    pub(crate) pending_merge: Option<PendingMerge>,
    pub(crate) press_screen: Option<Vec2>,
    pub(crate) press_worker: Option<WorkerId>,
    pub(crate) press_camera: Option<Vec2>,
    pub(crate) dragging_worker: Option<WorkerId>,
    pub(crate) hovered_cell: Option<CellCoord>,
}

fn worker_level(view: &LevelView, worker_id: WorkerId) -> u32 {
    view.workers
        .iter()
        .find(|w| w.id == worker_id)
        .map(|w| w.worker_level)
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn map_interaction(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut camera: ResMut<MapCamera>,
    mut input: ResMut<MapInputState>,
    cache: Res<LevelViewCache>,
    engine: Res<EngineResource>,
    mut events: MessageWriter<EngineCommandEvent>,
    modal: Query<&Visibility, With<MergeModalRoot>>,
) {
    let Some(mouse) = mouse else {
        return;
    };
    let Ok(window) = window.single() else {
        return;
    };
    if modal.single().is_ok_and(|v| *v == Visibility::Visible) {
        return;
    }
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    if cursor.x >= window.width() - SIDEBAR_WIDTH {
        return;
    }
    let Some(view) = cache.view.as_ref() else {
        return;
    };

    let tile = effective_tile_size(window);
    let level_id = engine.current_level();

    if mouse.just_pressed(MouseButton::Left) {
        input.press_screen = Some(cursor);
        input.press_camera = Some(Vec2::new(camera.x, camera.y));
        let cell = cursor_to_cell(cursor, &camera, window, tile);
        input.press_worker = worker_on_cell(view, cell);
    }

    if mouse.pressed(MouseButton::Left)
        && let (Some(press), Some(cam_start)) = (input.press_screen, input.press_camera)
    {
        let delta = cursor - press;
        if let Some(worker_id) = input.press_worker {
            if delta.length_squared() > CLICK_MOVE_THRESHOLD_SQ {
                input.dragging_worker = Some(worker_id);
            }
        } else if delta.length_squared() > CLICK_MOVE_THRESHOLD_SQ {
            camera.x = cam_start.x + delta.x;
            camera.y = cam_start.y - delta.y;
            clamp_camera(&mut camera, window);
        }
    }

    if mouse.just_released(MouseButton::Left) {
        let release_cell = cursor_to_cell(cursor, &camera, window, tile);
        let press_worker = input.press_worker.take();
        let press_screen = input.press_screen.take();
        input.press_camera = None;
        let dragging = input.dragging_worker.take();

        let Some(press) = press_screen else {
            return;
        };
        let delta = cursor - press;
        if delta.length_squared() <= CLICK_MOVE_THRESHOLD_SQ {
            let clicked_worker = press_worker.or_else(|| worker_on_cell(view, release_cell));
            handle_map_click(
                &mut input,
                view,
                clicked_worker,
                release_cell,
                level_id,
                &mut events,
            );
        } else if let Some(worker_id) = dragging.or(press_worker) {
            handle_worker_drag_drop(
                &mut input,
                view,
                worker_id,
                release_cell,
                level_id,
                &mut events,
            );
        }
    }
}

fn handle_map_click(
    input: &mut MapInputState,
    view: &LevelView,
    press_worker: Option<WorkerId>,
    release_cell: CellCoord,
    level_id: mining_shared::ids::LevelId,
    events: &mut MessageWriter<EngineCommandEvent>,
) {
    if let Some(pressed) = press_worker {
        match input.selected_worker {
            None => input.selected_worker = Some(pressed),
            Some(sel) if sel == pressed => input.selected_worker = None,
            Some(sel) => {
                if worker_level(view, pressed) == worker_level(view, sel) {
                    input.pending_merge = Some(PendingMerge {
                        worker_a: sel,
                        worker_b: pressed,
                        level: worker_level(view, sel),
                    });
                }
                input.selected_worker = None;
            }
        }
        return;
    }

    let Some(selected) = input.selected_worker.take() else {
        return;
    };

    if let Some(deposit) = deposit_at_cell(view, release_cell) {
        events.write(EngineCommandEvent::new(
            EngineCommand::AssignWorkerToDeposit {
                worker_id: selected,
                level_id,
                target_cell_id: deposit.id,
            },
        ));
    } else if let Some(cell) = placement_cell_at(view, release_cell) {
        events.write(EngineCommandEvent::new(EngineCommand::PlaceWorker {
            worker_id: selected,
            level_id,
            cell_id: cell.id,
        }));
    } else {
        input.selected_worker = Some(selected);
    }
}

fn handle_worker_drag_drop(
    input: &mut MapInputState,
    view: &LevelView,
    worker_id: WorkerId,
    release_cell: CellCoord,
    level_id: mining_shared::ids::LevelId,
    events: &mut MessageWriter<EngineCommandEvent>,
) {
    if let Some(target_id) = worker_on_cell(view, release_cell)
        && target_id != worker_id
    {
        events.write(EngineCommandEvent::new(EngineCommand::MergeWorkers {
            a: worker_id,
            b: target_id,
        }));
        input.selected_worker = None;
        return;
    }
    if let Some(deposit) = deposit_at_cell(view, release_cell) {
        events.write(EngineCommandEvent::new(
            EngineCommand::AssignWorkerToDeposit {
                worker_id,
                level_id,
                target_cell_id: deposit.id,
            },
        ));
        input.selected_worker = None;
    }
}

pub(crate) fn map_keyboard_shortcuts(
    keyboard: Option<Res<ButtonInput<KeyCode>>>,
    mut input: ResMut<MapInputState>,
) {
    let Some(keyboard) = keyboard else {
        return;
    };
    if keyboard.just_pressed(KeyCode::Escape) {
        input.selected_worker = None;
        input.pending_merge = None;
        input.dragging_worker = None;
        input.press_worker = None;
        input.press_screen = None;
        input.press_camera = None;
    }
}

pub(crate) fn keyboard_input_to_commands(
    keyboard: Option<Res<ButtonInput<KeyCode>>>,
    mut events: MessageWriter<EngineCommandEvent>,
) {
    let Some(keyboard) = keyboard else {
        return;
    };
    if keyboard.just_pressed(KeyCode::KeyB) {
        events.write(EngineCommandEvent::new(EngineCommand::BuyWorker));
    }
    if keyboard.just_pressed(KeyCode::KeyP) {
        events.write(EngineCommandEvent::new(EngineCommand::Save));
    }
}
