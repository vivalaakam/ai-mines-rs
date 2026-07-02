use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
    path::PathBuf,
};

use bevy::prelude::*;
use bevy::window::{MonitorSelection, PrimaryWindow, WindowMode, WindowPlugin};
use mining_engine::{
    ApplyResult, EngineCommand, EngineEvent, EngineQuery, GameEngine, GameEngineImpl, LevelView,
    ReadResult, Viewport,
    state::{BalanceConfig, NewGameConfig, RulesConfig},
};
use mining_persistence_sqlite::PersistenceAdapter;
use mining_shared::{
    cell::{CellAccessibility, CellKind, CellVisibility},
    ids::{CellId, LevelId, WorkerId},
    types::CellCoord,
};

const TILE_SIZE: f32 = 24.0;
const SIDEBAR_WIDTH: f32 = 300.0;
/// Go `render.MapWidth` at reference resolution (1280 - sidebar).
const REF_MAP_WIDTH: f32 = 980.0;

fn map_area_width(window: &Window) -> f32 {
    (window.width() - SIDEBAR_WIDTH).max(REF_MAP_WIDTH * 0.5)
}

/// Pixel size of one cell on screen — scales with map column width like Go's canvas scale.
fn effective_tile_size(window: &Window) -> f32 {
    map_area_width(window) / (REF_MAP_WIDTH / TILE_SIZE)
}

fn cell_world_pos(coord: CellCoord, tile: f32) -> Vec3 {
    Vec3::new(
        coord.x() as f32 * tile + tile * 0.5,
        -(coord.y() as f32 * tile + tile * 0.5),
        0.0,
    )
}

#[derive(Resource)]
pub struct EngineResource {
    engine: GameEngineImpl,
}

impl EngineResource {
    fn new() -> Self {
        Self {
            engine: GameEngineImpl::new(NewGameConfig {
                seed_phrase: "bevy".into(),
                base_level_size: 5,
                level_size_multiplier: NewGameConfig::MVP_LEVEL_SIZE_MULTIPLIER,
                max_level_size: 64,
                balance: BalanceConfig::default(),
                rules: RulesConfig::default(),
            }),
        }
    }

    fn apply(&mut self, command: EngineCommand) -> ApplyResult {
        self.engine.apply(command)
    }

    fn current_level(&self) -> LevelId {
        self.engine
            .export_state()
            .levels
            .values()
            .find(|l| l.is_current)
            .map(|l| l.id)
            .unwrap_or_else(|| LevelId::new(1))
    }
}

impl Deref for EngineResource {
    type Target = GameEngineImpl;

    fn deref(&self) -> &Self::Target {
        &self.engine
    }
}

impl DerefMut for EngineResource {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.engine
    }
}

#[derive(Resource, Clone)]
struct SavePath(PathBuf);

impl Default for SavePath {
    fn default() -> Self {
        Self(std::env::temp_dir().join("ai_mines_autosave.sqlite"))
    }
}

#[derive(Resource)]
struct MapCamera {
    x: f32,
    y: f32,
}

impl Default for MapCamera {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0 }
    }
}

const CLICK_MOVE_THRESHOLD_SQ: f32 = 36.0;

#[derive(Clone, Copy)]
struct PendingMerge {
    worker_a: WorkerId,
    worker_b: WorkerId,
    level: u32,
}

#[derive(Resource, Default)]
struct MapInputState {
    selected_worker: Option<WorkerId>,
    pending_merge: Option<PendingMerge>,
    press_screen: Option<Vec2>,
    press_worker: Option<WorkerId>,
    press_camera: Option<Vec2>,
}

#[derive(Resource, Default)]
struct MapEntities {
    cells: HashMap<CellCoord, Entity>,
    workers: HashMap<WorkerId, Entity>,
}

#[derive(Component)]
#[expect(dead_code)]
struct MapCell {
    coord: CellCoord,
    cell_id: CellId,
}

#[derive(Component)]
#[expect(dead_code)]
struct MapWorker {
    worker_id: WorkerId,
}

#[derive(Component)]
struct HudText;

#[derive(Component)]
struct MergeModalRoot;

#[derive(Component)]
struct MergeModalLabel;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum MergeModalAction {
    Yes,
    No,
}

#[derive(Component, Clone, Copy)]
enum UiAction {
    BuyWorker,
    AcceptFirstOrder,
    Descend,
}

#[derive(Event, Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineCommandEvent(pub EngineCommand);

pub struct MiningAppPlugin;

impl Plugin for MiningAppPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(EngineResource::new())
            .insert_resource(SavePath::default())
            .init_resource::<MapCamera>()
            .init_resource::<MapInputState>()
            .init_resource::<MapEntities>()
            .add_message::<EngineCommandEvent>()
            .add_systems(
                Startup,
                (
                    setup_camera,
                    spawn_hud,
                    spawn_merge_modal,
                    spawn_ui_actions,
                    center_camera_on_start,
                ),
            )
            .add_systems(
                Update,
                (
                    camera_controls,
                    map_interaction,
                    merge_modal_clicks,
                    sync_merge_modal,
                    keyboard_input_to_commands,
                    ui_action_to_commands,
                    dispatch_engine_commands,
                    tick_loop,
                    sync_level_view,
                    refresh_hud,
                ),
            );
    }
}

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                mode: WindowMode::BorderlessFullscreen(MonitorSelection::Primary),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(MiningAppPlugin)
        .run();
}

fn setup_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}

fn spawn_hud(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Px(SIDEBAR_WIDTH),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(12.0)),
                row_gap: Val::Px(6.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            BackgroundColor(Color::srgb(0.086, 0.086, 0.102)),
        ))
        .with_children(|sidebar| {
            sidebar.spawn((
                Text::new("loading…"),
                TextFont {
                    font_size: FontSize::Px(15.0),
                    ..default()
                },
                TextColor(Color::srgb(0.92, 0.92, 0.95)),
                HudText,
            ));
        });
}

fn center_camera_on_start(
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

fn cursor_to_cell(cursor: Vec2, camera: &MapCamera, tile: f32) -> CellCoord {
    let world_x = camera.x + cursor.x;
    let world_y = camera.y + cursor.y;
    CellCoord::new(
        (world_x / tile).floor() as i32,
        (world_y / tile).floor() as i32,
    )
}

fn spawn_merge_modal(mut commands: Commands) {
    commands
        .spawn((
            MergeModalRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Visibility::Hidden,
            GlobalZIndex(100),
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.5)),
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(16.0)),
                    row_gap: Val::Px(12.0),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.12, 0.12, 0.14)),
                BorderColor::all(Color::srgb(0.45, 0.45, 0.5)),
            ))
            .with_children(|panel| {
                panel.spawn((
                    Text::new("Merge workers?"),
                    TextFont {
                        font_size: FontSize::Px(16.0),
                        ..default()
                    },
                    TextColor(Color::WHITE),
                    MergeModalLabel,
                ));
                panel
                    .spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(12.0),
                        ..default()
                    })
                    .with_children(|row| {
                        for (label, action, color) in [
                            ("Yes", MergeModalAction::Yes, Color::srgb(0.24, 0.55, 0.28)),
                            ("No", MergeModalAction::No, Color::srgb(0.55, 0.24, 0.24)),
                        ] {
                            row.spawn((
                                Button,
                                action,
                                Node {
                                    padding: UiRect::axes(Val::Px(20.0), Val::Px(8.0)),
                                    ..default()
                                },
                                BackgroundColor(color),
                            ))
                            .with_children(|btn| {
                                btn.spawn((
                                    Text::new(label),
                                    TextFont {
                                        font_size: FontSize::Px(14.0),
                                        ..default()
                                    },
                                    TextColor(Color::WHITE),
                                ));
                            });
                        }
                    });
            });
        });
}

fn spawn_ui_actions(mut commands: Commands) {
    commands.spawn((Name::new("buy-worker"), UiAction::BuyWorker));
    commands.spawn((Name::new("accept-order"), UiAction::AcceptFirstOrder));
    commands.spawn((Name::new("descend"), UiAction::Descend));
}

fn viewport_for_window(camera: &MapCamera, window: &Window) -> Viewport {
    let tile = effective_tile_size(window);
    let map_w = map_area_width(window);
    let w = ((map_w / tile).ceil() as u32).clamp(20, 80);
    let h = ((window.height() / tile).ceil() as u32).clamp(15, 60);
    Viewport {
        x: (camera.x / tile).floor() as i32,
        y: (camera.y / tile).floor() as i32,
        width: w,
        height: h,
    }
}

fn cell_color(
    kind: CellKind,
    visibility: CellVisibility,
    accessibility: CellAccessibility,
) -> Color {
    if visibility == CellVisibility::Unknown {
        return Color::srgb(0.15, 0.15, 0.17);
    }
    let base = match kind {
        CellKind::Empty => Color::srgb(0.27, 0.27, 0.31),
        CellKind::Deposit => Color::srgb(0.43, 0.31, 0.22),
        CellKind::Obstacle => Color::srgb(0.18, 0.18, 0.20),
        CellKind::StairsArea => Color::srgb(0.78, 0.67, 0.24),
    };
    if accessibility == CellAccessibility::Reachable {
        brighten(base, 0.10)
    } else {
        base
    }
}

fn brighten(color: Color, amount: f32) -> Color {
    let [r, g, b, a] = color.to_srgba().to_f32_array();
    Color::srgba(
        (r + amount).min(1.0),
        (g + amount).min(1.0),
        (b + amount).min(1.0),
        a,
    )
}

#[allow(clippy::too_many_arguments)]
fn sync_level_view(
    mut commands: Commands,
    engine: Res<EngineResource>,
    camera: Res<MapCamera>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut map: ResMut<MapEntities>,
    input: Res<MapInputState>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let level_id = engine.current_level();
    let viewport = viewport_for_window(&camera, window);
    let ReadResult::LevelView(view) = engine
        .engine
        .read(EngineQuery::GetLevelView { level_id, viewport })
    else {
        return;
    };

    let tile = effective_tile_size(window);
    let sprite_size = tile - 1.0;

    for entity in map.cells.drain().map(|(_, e)| e) {
        commands.entity(entity).despawn();
    }
    for entity in map.workers.drain().map(|(_, e)| e) {
        commands.entity(entity).despawn();
    }

    for cell in &view.cells {
        let color = cell_color(cell.kind, cell.visibility, cell.accessibility);
        let entity = commands
            .spawn((
                Sprite {
                    color,
                    custom_size: Some(Vec2::splat(sprite_size)),
                    ..default()
                },
                Transform::from_translation(cell_world_pos(cell.coord, tile)),
                MapCell {
                    coord: cell.coord,
                    cell_id: cell.id,
                },
            ))
            .id();
        map.cells.insert(cell.coord, entity);
    }

    for worker in &view.workers {
        let pos = worker
            .position
            .or_else(|| {
                worker
                    .position_cell
                    .and_then(|id| view.cells.iter().find(|c| c.id == id).map(|c| c.coord))
            })
            .unwrap_or(CellCoord::new(0, 0));
        let color = if input.selected_worker == Some(worker.id) {
            Color::srgb(1.0, 0.85, 0.2)
        } else if input.press_worker == Some(worker.id) {
            Color::srgb(0.95, 0.65, 0.25)
        } else {
            Color::srgb(0.2, 0.55, 0.95)
        };
        let entity = commands
            .spawn((
                Sprite {
                    color,
                    custom_size: Some(Vec2::splat(sprite_size * 0.55)),
                    ..default()
                },
                Transform::from_translation(cell_world_pos(pos, tile).with_z(1.0)),
                MapWorker {
                    worker_id: worker.id,
                },
            ))
            .id();
        map.workers.insert(worker.id, entity);
    }
}

fn camera_controls(
    keyboard: Option<Res<ButtonInput<KeyCode>>>,
    mut camera: ResMut<MapCamera>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut cam: Query<&mut Transform, With<Camera2d>>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let map_w = map_area_width(window);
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
            camera.x + map_w * 0.5,
            -(camera.y + window.height() * 0.5),
            0.0,
        );
    }
}

fn clamp_camera(camera: &mut MapCamera, window: &Window) {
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

fn map_interaction(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut camera: ResMut<MapCamera>,
    mut input: ResMut<MapInputState>,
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

    let tile = effective_tile_size(window);
    let level_id = engine.current_level();
    let viewport = viewport_for_window(&camera, window);
    let ReadResult::LevelView(view) = engine
        .engine
        .read(EngineQuery::GetLevelView { level_id, viewport })
    else {
        return;
    };

    if mouse.just_pressed(MouseButton::Left) {
        input.press_screen = Some(cursor);
        input.press_camera = Some(Vec2::new(camera.x, camera.y));
        let cell = cursor_to_cell(cursor, &camera, tile);
        input.press_worker = worker_at_cell(&view, cell).map(|w| w.id);
    }

    if mouse.pressed(MouseButton::Left)
        && let (Some(press), Some(cam_start)) = (input.press_screen, input.press_camera)
    {
        let delta = cursor - press;
        if input.press_worker.is_none() && delta.length_squared() > CLICK_MOVE_THRESHOLD_SQ {
            camera.x = cam_start.x + delta.x;
            camera.y = cam_start.y - delta.y;
            clamp_camera(&mut camera, window);
        }
    }

    if mouse.just_released(MouseButton::Left) {
        let release_cell = cursor_to_cell(cursor, &camera, tile);
        let press_worker = input.press_worker.take();
        let press_screen = input.press_screen.take();
        input.press_camera = None;

        let Some(press) = press_screen else {
            return;
        };
        let delta = cursor - press;
        if delta.length_squared() <= CLICK_MOVE_THRESHOLD_SQ {
            handle_map_click(
                &mut input,
                &view,
                press_worker,
                release_cell,
                level_id,
                &mut events,
            );
        } else if let Some(worker_id) = press_worker {
            handle_worker_drag_drop(
                &mut input,
                &view,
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
    level_id: LevelId,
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
        events.write(EngineCommandEvent(EngineCommand::AssignWorkerToDeposit {
            worker_id: selected,
            level_id,
            target_cell_id: deposit.id,
        }));
    } else if let Some(cell) = placement_cell_at(view, release_cell) {
        events.write(EngineCommandEvent(EngineCommand::PlaceWorker {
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
    level_id: LevelId,
    events: &mut MessageWriter<EngineCommandEvent>,
) {
    if let Some(target) = worker_at_cell(view, release_cell)
        && target.id != worker_id
    {
        events.write(EngineCommandEvent(EngineCommand::MergeWorkers {
            a: worker_id,
            b: target.id,
        }));
        input.selected_worker = None;
        return;
    }
    if let Some(deposit) = deposit_at_cell(view, release_cell) {
        events.write(EngineCommandEvent(EngineCommand::AssignWorkerToDeposit {
            worker_id,
            level_id,
            target_cell_id: deposit.id,
        }));
        input.selected_worker = None;
    }
}

fn merge_modal_clicks(
    mut input: ResMut<MapInputState>,
    mut events: MessageWriter<EngineCommandEvent>,
    interaction: Query<(&Interaction, &MergeModalAction), Changed<Interaction>>,
) {
    for (state, action) in &interaction {
        if *state != Interaction::Pressed {
            continue;
        }
        let Some(merge) = input.pending_merge.take() else {
            continue;
        };
        if *action == MergeModalAction::Yes {
            events.write(EngineCommandEvent(EngineCommand::MergeWorkers {
                a: merge.worker_a,
                b: merge.worker_b,
            }));
            input.selected_worker = None;
        }
    }
}

fn sync_merge_modal(
    input: Res<MapInputState>,
    mut modal: Query<&mut Visibility, With<MergeModalRoot>>,
    mut label: Query<&mut Text, With<MergeModalLabel>>,
) {
    let visible = input.pending_merge.is_some();
    for mut vis in &mut modal {
        *vis = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    if let Some(merge) = input.pending_merge {
        for mut text in &mut label {
            **text = format!("Merge two Lv{} workers?", merge.level);
        }
    }
}

fn worker_level(view: &LevelView, worker_id: WorkerId) -> u32 {
    view.workers
        .iter()
        .find(|w| w.id == worker_id)
        .map(|w| w.worker_level)
        .unwrap_or(0)
}

fn placement_cell_at(
    view: &LevelView,
    coord: CellCoord,
) -> Option<&mining_engine::read::LevelViewCell> {
    view.cells.iter().find(|c| {
        c.coord == coord
            && c.visibility == CellVisibility::Scouted
            && matches!(c.kind, CellKind::Empty | CellKind::StairsArea)
    })
}

fn worker_at_cell(
    view: &LevelView,
    coord: CellCoord,
) -> Option<&mining_engine::read::LevelViewWorker> {
    view.workers.iter().find(|w| w.position == Some(coord))
}

fn deposit_at_cell(
    view: &LevelView,
    coord: CellCoord,
) -> Option<&mining_engine::read::LevelViewCell> {
    view.cells.iter().find(|c| {
        c.coord == coord && c.kind == CellKind::Deposit && c.visibility == CellVisibility::Scouted
    })
}

fn keyboard_input_to_commands(
    keyboard: Option<Res<ButtonInput<KeyCode>>>,
    mut events: MessageWriter<EngineCommandEvent>,
) {
    let Some(keyboard) = keyboard else {
        return;
    };
    if keyboard.just_pressed(KeyCode::KeyB) {
        events.write(EngineCommandEvent(EngineCommand::BuyWorker));
    }
    if keyboard.just_pressed(KeyCode::KeyP) {
        events.write(EngineCommandEvent(EngineCommand::Save));
    }
}

fn ui_action_to_commands(
    actions: Query<&UiAction, Added<UiAction>>,
    engine: Res<EngineResource>,
    mut events: MessageWriter<EngineCommandEvent>,
) {
    for action in &actions {
        let command = match *action {
            UiAction::BuyWorker => EngineCommand::BuyWorker,
            UiAction::AcceptFirstOrder => {
                let ReadResult::AvailableOrders(snapshot) =
                    engine.engine.read(EngineQuery::GetAvailableOrders)
                else {
                    continue;
                };
                let Some(order) = snapshot.orders.first() else {
                    continue;
                };
                EngineCommand::AcceptOrder { order_id: order.id }
            }
            UiAction::Descend => EngineCommand::DescendToLevel,
        };
        events.write(EngineCommandEvent(command));
    }
}

fn dispatch_engine_commands(
    mut engine: ResMut<EngineResource>,
    save_path: Res<SavePath>,
    mut events: MessageReader<EngineCommandEvent>,
) {
    for event in events.read() {
        let result = engine.apply(event.0);
        handle_engine_events(&engine, &save_path, &result.events);
    }
}

fn tick_loop(
    time: Option<Res<Time>>,
    mut engine: ResMut<EngineResource>,
    save_path: Res<SavePath>,
) {
    let Some(time) = time else {
        return;
    };
    let ticks = time.delta_secs().floor() as u64;
    if ticks == 0 {
        return;
    }
    let result = engine.apply(EngineCommand::Tick {
        ticks_passed: ticks,
    });
    handle_engine_events(&engine, &save_path, &result.events);
}

fn refresh_hud(engine: Res<EngineResource>, mut hud: Query<&mut Text, With<HudText>>) {
    let ReadResult::PlayerSummary(summary) = engine.engine.read(EngineQuery::GetPlayerSummary)
    else {
        return;
    };
    let ReadResult::AvailableOrders(available) =
        engine.engine.read(EngineQuery::GetAvailableOrders)
    else {
        return;
    };
    let ReadResult::ActiveOrders(active) = engine.engine.read(EngineQuery::GetActiveOrders) else {
        return;
    };
    let ReadResult::Resources(resources) = engine.engine.read(EngineQuery::GetResources) else {
        return;
    };
    let level_id = engine.current_level();
    let ReadResult::LevelOverview(level) = engine
        .engine
        .read(EngineQuery::GetLevelOverview { level_id })
    else {
        return;
    };

    let mut lines = vec![
        format!("tick {}  money {}", summary.tick.get(), summary.money.get()),
        format!(
            "level {} depth {}  workers {}",
            level_id.get(),
            level.depth,
            summary.worker_count
        ),
        format!(
            "orders active {} / available {}",
            active.orders.len(),
            available.orders.len()
        ),
        format!(
            "stairs {}",
            if level.stairs_reachable {
                "reachable"
            } else {
                "blocked"
            }
        ),
        String::new(),
        "Resources:".to_string(),
    ];
    let mut any_resource = false;
    for resource in &resources.resources {
        if resource.total_stored == 0 {
            continue;
        }
        any_resource = true;
        lines.push(format!("  {}: {}", resource.name, resource.total_stored));
    }
    if !any_resource {
        lines.push("  (none mined yet)".to_string());
    }
    lines.push(String::new());
    lines.push("[B] buy worker  [P] save".to_string());
    lines.push("LMB: select / drag map / assign".to_string());
    lines.push("merge: click same-level worker".to_string());

    for mut text in &mut hud {
        **text = lines.join("\n");
    }
}

fn handle_engine_events(engine: &EngineResource, save_path: &SavePath, events: &[EngineEvent]) {
    if events
        .iter()
        .any(|event| matches!(event, EngineEvent::AutosaveRequested))
    {
        let _ = PersistenceAdapter::save(&engine.engine.export_state(), &save_path.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::app::ScheduleRunnerPlugin;
    use mining_shared::ids::ResourceId;

    #[test]
    fn app_starts_headless_without_panic() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins.set(ScheduleRunnerPlugin::run_once()))
            .add_plugins(MiningAppPlugin);
        app.update();
    }

    #[test]
    fn input_dispatches_command() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(EngineResource::new())
            .insert_resource(SavePath::default())
            .add_message::<EngineCommandEvent>()
            .add_systems(Update, dispatch_engine_commands);
        app.world_mut()
            .write_message(EngineCommandEvent(EngineCommand::Save));
        app.world_mut()
            .write_message(EngineCommandEvent(EngineCommand::BuyStorage {
                resource_id: ResourceId::new(1),
            }));
        app.update();
        let engine = app.world().resource::<EngineResource>();
        let ReadResult::Storages(storages) = engine.engine.read(EngineQuery::GetStorages) else {
            panic!("wrong read result");
        };
        assert_eq!(storages.len(), 13);
    }

    #[test]
    fn autosave_event_writes_sqlite_file() {
        let path = std::env::temp_dir().join(format!(
            "ai_mines_bevy_autosave_{}.sqlite",
            std::process::id()
        ));
        let mut engine = EngineResource::new();
        let result = engine.apply(EngineCommand::Save);
        handle_engine_events(&engine, &SavePath(path.clone()), &result.events);
        assert!(path.exists());
        let _ = std::fs::remove_file(path);
    }
}
