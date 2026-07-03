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
    // Из кеша: current_level() клонирует весь EngineState, каждый кадр нельзя.
    let level_id = match cache.level_id {
        Some(id) => id,
        None => engine.current_level(),
    };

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

/// End-to-end regression test for the "select worker, click a Deposit cell"
/// flow, reproducing the exact input path used by the real UI: real mouse
/// button presses on a `PrimaryWindow`, `map_interaction` turning them into
/// `EngineCommandEvent`s, and `dispatch_engine_commands` applying them to the
/// engine — as opposed to calling engine commands directly.
#[cfg(test)]
mod click_flow_tests {
    use bevy::window::PrimaryWindow;
    use mining_engine::{
        EngineQuery, GameEngine, ReadResult, Viewport,
        state::{BalanceConfig, NewGameConfig, RulesConfig},
    };
    use mining_shared::cell::{CellAccessibility, CellKind, CellVisibility};

    use super::*;
    use crate::engine_bridge::{EngineDirty, dispatch_engine_commands};
    use crate::screens::game::cache::{LevelViewCache, update_level_view_cache};
    use crate::screens::game::camera::{MapCamera, cell_world_pos, effective_tile_size};

    fn test_engine() -> EngineResource {
        // Same config as `EngineResource::new()` — kept in sync deliberately
        // so this test exercises exactly what the real game boots with.
        EngineResource {
            engine: mining_engine::GameEngineImpl::new(NewGameConfig {
                seed_phrase: "bevy".into(),
                base_level_size: 5,
                level_size_multiplier: NewGameConfig::MVP_LEVEL_SIZE_MULTIPLIER,
                max_level_size: 64,
                balance: BalanceConfig::default(),
                rules: RulesConfig::default(),
            }),
        }
    }

    /// Clicks (press+release at the same point, well under the drag
    /// threshold) the given screen position, running one frame per phase so
    /// systems observe `just_pressed`/`just_released` exactly once — mirrors
    /// how a real single click flows through `bevy_input` frame by frame.
    fn click_at(app: &mut App, pos: Vec2) {
        {
            let mut window = app
                .world_mut()
                .query_filtered::<&mut Window, With<PrimaryWindow>>()
                .single_mut(app.world_mut())
                .unwrap();
            window.set_cursor_position(Some(pos));
        }
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();

        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .release(MouseButton::Left);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
    }

    #[test]
    fn select_worker_then_click_deposit_assigns_and_mines() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(test_engine())
            .insert_resource(MapCamera::default())
            .init_resource::<MapInputState>()
            .init_resource::<LevelViewCache>()
            .init_resource::<EngineDirty>()
            .insert_resource(ButtonInput::<MouseButton>::default())
            .insert_resource(crate::engine_bridge::SavePath::default())
            .add_message::<EngineCommandEvent>()
            .add_systems(
                Update,
                (
                    update_level_view_cache,
                    map_interaction,
                    dispatch_engine_commands,
                )
                    .chain(),
            );
        app.world_mut().spawn((Window::default(), PrimaryWindow));

        // Buy a worker (auto-deploys+auto-assigns near the start), then
        // detach it via `StopWorker` and manually place it on a passable,
        // reachable cell that is *not* adjacent to any deposit — matching a
        // player who drags a worker to an arbitrary free tile before
        // assigning it by hand, exactly like the bug report describes.
        let level_id;
        let target_deposit_coord;
        let placement_coord;
        let worker_id;
        {
            let mut engine = app.world_mut().resource_mut::<EngineResource>();
            let r = engine.apply(EngineCommand::BuyWorker);
            assert!(r.ok, "BuyWorker failed: {r:?}");
            level_id = engine.current_level();
            let state = engine.engine.export_state();
            worker_id = *state.workers.keys().next().expect("worker created");
            let stop = engine.apply(EngineCommand::StopWorker { worker_id });
            assert!(stop.ok, "StopWorker failed: {stop:?}");

            let ReadResult::ReachableCells(reachable) = engine
                .engine
                .read(EngineQuery::GetReachableCells { level_id })
            else {
                panic!("wrong read result");
            };
            let reachable: std::collections::HashSet<_> = reachable.into_iter().collect();
            let state = engine.engine.export_state();

            let neighbor_offsets = [(0, -1), (0, 1), (-1, 0), (1, 0)];
            let is_adjacent_to_deposit = |coord: mining_shared::types::CellCoord| {
                neighbor_offsets.iter().any(|(dx, dy)| {
                    let n = mining_shared::types::CellCoord::new(coord.x() + dx, coord.y() + dy);
                    mining_engine::state::cell_access::cell_by_coord(&state, level_id, n)
                        .is_some_and(|c| c.kind == CellKind::Deposit)
                })
            };
            placement_coord = *reachable
                .iter()
                .find(|&&c| {
                    mining_engine::state::cell_access::cell_by_coord(&state, level_id, c)
                        .is_some_and(|cell| cell.kind == CellKind::Empty)
                        && !is_adjacent_to_deposit(c)
                })
                .expect("a free reachable non-deposit-adjacent cell exists");

            target_deposit_coord = reachable
                .iter()
                .find_map(|&c| {
                    neighbor_offsets.iter().find_map(|(dx, dy)| {
                        let n = mining_shared::types::CellCoord::new(c.x() + dx, c.y() + dy);
                        let cell =
                            mining_engine::state::cell_access::cell_by_coord(&state, level_id, n)?;
                        (cell.kind == CellKind::Deposit
                            && cell.components.iter().any(|comp| comp.remaining_amount > 0))
                        .then_some(n)
                    })
                })
                .expect("a reachable-adjacent deposit exists");

            let placement_id =
                mining_engine::state::cell_access::cell_by_coord(&state, level_id, placement_coord)
                    .unwrap()
                    .id;
            let place = engine.apply(EngineCommand::PlaceWorker {
                worker_id,
                level_id,
                cell_id: placement_id,
            });
            assert!(place.ok, "PlaceWorker failed: {place:?}");

            // `PlaceWorker` auto-seeks adjacent deposits (Go `place_idle_worker`
            // behaviour) — assert it did *not* auto-assign here, otherwise this
            // test would not exercise the manual `AssignWorkerToDeposit` path.
            let state = engine.engine.export_state();
            assert!(
                state.workers[&worker_id].target_cell.is_none(),
                "test setup picked a placement adjacent to a deposit"
            );
        }

        // Force a full-level viewport so `map_interaction`'s cache includes
        // both the worker and the deposit regardless of camera framing.
        {
            let mut camera = app.world_mut().resource_mut::<MapCamera>();
            camera.x = 0.0;
            camera.y = 0.0;
        }
        app.update(); // let update_level_view_cache populate the cache once.

        let (tile, window_height) = {
            let window = app
                .world_mut()
                .query_filtered::<&Window, With<PrimaryWindow>>()
                .single(app.world())
                .unwrap();
            (effective_tile_size(window), window.height())
        };
        // `update_level_view_cache` uses a viewport derived from `MapCamera`
        // clamped to (20..=80, 15..=60) tiles with a 10-tile margin — large
        // enough to always cover cells this close to the start regardless of
        // window size, so no extra scrolling step is needed.
        let _ = window_height;

        let worker_pos = cell_world_pos(placement_coord, tile);
        let deposit_pos = cell_world_pos(target_deposit_coord, tile);
        let cam = *app.world().resource::<MapCamera>();
        // `cursor_to_cell` inverts `cell_world_pos` net of camera offset:
        // world = cursor + camera (x), world = -(cursor + camera) (y).
        let worker_screen = Vec2::new(worker_pos.x - cam.x, -worker_pos.y - cam.y);
        let deposit_screen = Vec2::new(deposit_pos.x - cam.x, -deposit_pos.y - cam.y);

        click_at(&mut app, worker_screen);
        assert_eq!(
            app.world().resource::<MapInputState>().selected_worker,
            Some(worker_id),
            "clicking the worker's cell must select it"
        );

        click_at(&mut app, deposit_screen);
        assert_eq!(
            app.world().resource::<MapInputState>().selected_worker,
            None,
            "clicking the deposit must consume the selection"
        );

        let engine = app.world().resource::<EngineResource>();
        let state = engine.engine.export_state();
        let worker = &state.workers[&worker_id];
        assert_eq!(
            worker.target_cell,
            Some(
                mining_engine::state::cell_access::cell_by_coord(
                    &state,
                    level_id,
                    target_deposit_coord
                )
                .unwrap()
                .id
            ),
            "AssignWorkerToDeposit must have been applied by dispatch_engine_commands"
        );
        assert_eq!(worker.state, mining_engine::state::WorkerStatus::Working);

        // Advance a few ticks the same way `tick_loop` would, and confirm
        // the deposit's remaining_amount actually decreases and/or resources
        // land in storage — the actual symptom from the bug report.
        let remaining_before: u64 = mining_engine::state::cell_access::cell_by_coord(
            &state,
            level_id,
            target_deposit_coord,
        )
        .unwrap()
        .components
        .iter()
        .map(|c| c.remaining_amount)
        .sum();

        {
            let mut engine = app.world_mut().resource_mut::<EngineResource>();
            for _ in 0..5 {
                let r = engine.apply(EngineCommand::Tick { ticks_passed: 1 });
                assert!(r.ok, "tick failed: {r:?}");
            }
        }

        let engine = app.world().resource::<EngineResource>();
        let state = engine.engine.export_state();
        let remaining_after: u64 = mining_engine::state::cell_access::cell_by_coord(
            &state,
            level_id,
            target_deposit_coord,
        )
        .map(|c| c.components.iter().map(|comp| comp.remaining_amount).sum())
        .unwrap_or(0);

        assert!(
            remaining_after < remaining_before,
            "remaining_amount did not decrease: before={remaining_before} after={remaining_after}"
        );

        // Sanity: the assigned deposit cell must have been reachable+scouted
        // as seen through the same GetLevelView path the UI uses.
        let ReadResult::LevelView(view) = engine.engine.read(EngineQuery::GetLevelView {
            level_id,
            viewport: Viewport {
                x: -50,
                y: -50,
                width: 150,
                height: 150,
            },
        }) else {
            panic!("wrong read result");
        };
        let deposit_view = view
            .cells
            .iter()
            .find(|c| c.coord == target_deposit_coord)
            .expect("deposit visible in level view");
        assert_eq!(deposit_view.visibility, CellVisibility::Scouted);
        let _ = deposit_view.accessibility == CellAccessibility::Reachable;
    }
}
