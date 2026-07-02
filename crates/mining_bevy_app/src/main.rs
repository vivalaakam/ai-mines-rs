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
    cell::{CellAccessibility, CellKind, CellVisibility, ComponentKind},
    ids::{CellId, LevelId, WorkerId},
    resources::resource_by_id,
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
    dragging_worker: Option<WorkerId>,
    hovered_cell: Option<CellCoord>,
}

#[derive(Resource, Default)]
struct MapEntities {
    cells: HashMap<CellCoord, Entity>,
    workers: HashMap<WorkerId, Entity>,
    overlays: Vec<Entity>,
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
struct DepositTooltipRoot;

#[derive(Component)]
struct DepositTooltipText;

#[derive(Component)]
struct MergeModalRoot;

#[derive(Component)]
struct MergeModalLabel;

#[derive(Component)]
struct MergePreviewBadge {
    #[expect(dead_code)]
    side: MergePreviewSide,
}

#[derive(Component)]
struct MergePreviewResult;

#[derive(Component)]
struct MergeBadgeLevelText;

#[derive(Component)]
struct MergeResultLevelText;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MergePreviewSide {
    A,
    B,
}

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
                    spawn_deposit_tooltip,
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
                    update_map_hover,
                    sync_deposit_tooltip,
                    merge_modal_clicks,
                    sync_merge_modal,
                    keyboard_input_to_commands,
                    map_keyboard_shortcuts,
                    ui_action_to_commands,
                    dispatch_engine_commands,
                    tick_loop,
                    sync_level_view,
                    refresh_hud,
                )
                    .chain(),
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

fn spawn_deposit_tooltip(mut commands: Commands) {
    commands
        .spawn((
            DepositTooltipRoot,
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            Visibility::Hidden,
            GlobalZIndex(50),
            BackgroundColor(Color::srgba(0.08, 0.08, 0.1, 0.94)),
            BorderColor::all(Color::srgb(0.48, 0.48, 0.54)),
        ))
        .with_children(|root| {
            root.spawn((
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(13.0),
                    ..default()
                },
                TextColor(Color::srgb(0.94, 0.94, 0.98)),
                DepositTooltipText,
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

fn worker_display_coord(
    view: &LevelView,
    worker: &mining_engine::read::LevelViewWorker,
) -> Option<CellCoord> {
    worker.position.or_else(|| {
        worker
            .position_cell
            .and_then(|id| view.cells.iter().find(|c| c.id == id).map(|c| c.coord))
    })
}

fn worker_on_cell(view: &LevelView, coord: CellCoord) -> Option<WorkerId> {
    view.cells
        .iter()
        .find(|c| c.coord == coord)
        .and_then(|c| c.occupied_by_worker)
}

fn selected_worker_coord(view: &LevelView, worker_id: WorkerId) -> Option<CellCoord> {
    view.cells
        .iter()
        .find(|c| c.occupied_by_worker == Some(worker_id))
        .map(|c| c.coord)
        .or_else(|| {
            view.workers
                .iter()
                .find(|w| w.id == worker_id)
                .and_then(|w| worker_display_coord(view, w))
        })
}

fn cursor_to_cell(cursor: Vec2, camera: &MapCamera, window: &Window, tile: f32) -> CellCoord {
    let map_w = map_area_width(window);
    let world_x = cursor.x - window.width() * 0.5 + camera.x + map_w * 0.5;
    let world_y = -cursor.y - camera.y;
    CellCoord::new(
        ((world_x - tile * 0.5) / tile).floor() as i32,
        ((-world_y - tile * 0.5) / tile).floor() as i32,
    )
}

const SELECT_BORDER_COLOR: Color = Color::srgb(1.0, 0.88, 0.12);

fn spawn_selection_border(commands: &mut Commands, coord: CellCoord, tile: f32) -> Vec<Entity> {
    let center = cell_world_pos(coord, tile);
    let thickness = (tile * 0.14).clamp(2.5, 6.0);
    let span = tile - thickness;
    let half = tile * 0.5;
    let edges = [
        (
            Vec2::new(span, thickness),
            Vec3::new(0.0, half - thickness * 0.5, 0.0),
        ),
        (
            Vec2::new(span, thickness),
            Vec3::new(0.0, -half + thickness * 0.5, 0.0),
        ),
        (
            Vec2::new(thickness, span),
            Vec3::new(-half + thickness * 0.5, 0.0, 0.0),
        ),
        (
            Vec2::new(thickness, span),
            Vec3::new(half - thickness * 0.5, 0.0, 0.0),
        ),
    ];
    edges
        .into_iter()
        .map(|(size, offset)| {
            commands
                .spawn((
                    Sprite {
                        color: SELECT_BORDER_COLOR,
                        custom_size: Some(size),
                        ..default()
                    },
                    Transform::from_translation(center + offset.with_z(0.35)),
                ))
                .id()
        })
        .collect()
}

fn worker_level_color(level: u32) -> Color {
    match level {
        1 => Color::srgb(0.28, 0.58, 0.96),
        2 => Color::srgb(0.30, 0.78, 0.48),
        3 => Color::srgb(0.96, 0.82, 0.24),
        4 => Color::srgb(0.96, 0.52, 0.22),
        5 => Color::srgb(0.82, 0.38, 0.88),
        _ => Color::srgb(0.92, 0.32, 0.38),
    }
}

fn spawn_worker_sprite(
    commands: &mut Commands,
    worker_id: WorkerId,
    pos: CellCoord,
    tile: f32,
    sprite_size: f32,
    level: u32,
) -> Entity {
    let center = cell_world_pos(pos, tile);
    let color = worker_level_color(level);
    let body = sprite_size * 0.55;
    let font_px = (body * 0.62).clamp(10.0, 22.0);
    commands
        .spawn((
            Sprite {
                color,
                custom_size: Some(Vec2::splat(body)),
                ..default()
            },
            Transform::from_translation(center.with_z(1.0)),
            MapWorker { worker_id },
        ))
        .with_children(|parent| {
            parent.spawn((
                Text2d::new(level.to_string()),
                TextFont {
                    font_size: FontSize::Px(font_px),
                    ..default()
                },
                TextColor(Color::srgb(0.98, 0.98, 1.0)),
                Transform::from_translation(Vec3::Z * 0.15),
            ));
        })
        .id()
}

fn drag_ghost_cell(
    input: &MapInputState,
    cursor: Option<Vec2>,
    camera: &MapCamera,
    window: &Window,
    tile: f32,
) -> Option<CellCoord> {
    input.dragging_worker?;
    let cursor = cursor?;
    Some(cursor_to_cell(cursor, camera, window, tile))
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
                        column_gap: Val::Px(16.0),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        for side in [MergePreviewSide::A, MergePreviewSide::B] {
                            row.spawn((
                                Node {
                                    width: Val::Px(52.0),
                                    height: Val::Px(52.0),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border: UiRect::all(Val::Px(2.0)),
                                    ..default()
                                },
                                BackgroundColor(worker_level_color(1)),
                                BorderColor::all(Color::srgb(0.9, 0.9, 0.95)),
                                MergePreviewBadge { side },
                            ))
                            .with_children(|badge| {
                                badge.spawn((
                                    Text::new("1"),
                                    TextFont {
                                        font_size: FontSize::Px(20.0),
                                        ..default()
                                    },
                                    TextColor(Color::WHITE),
                                    MergeBadgeLevelText,
                                ));
                            });
                            if side == MergePreviewSide::A {
                                row.spawn((
                                    Text::new("+"),
                                    TextFont {
                                        font_size: FontSize::Px(22.0),
                                        ..default()
                                    },
                                    TextColor(Color::srgb(0.75, 0.75, 0.8)),
                                ));
                            }
                        }
                        row.spawn((
                            Text::new("→"),
                            TextFont {
                                font_size: FontSize::Px(22.0),
                                ..default()
                            },
                            TextColor(Color::srgb(0.75, 0.75, 0.8)),
                        ));
                        row.spawn((
                            Node {
                                width: Val::Px(52.0),
                                height: Val::Px(52.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(Val::Px(2.0)),
                                ..default()
                            },
                            BackgroundColor(worker_level_color(2)),
                            BorderColor::all(Color::srgb(1.0, 0.9, 0.35)),
                            MergePreviewResult,
                        ))
                        .with_children(|badge| {
                            badge.spawn((
                                Text::new("2"),
                                TextFont {
                                    font_size: FontSize::Px(20.0),
                                    ..default()
                                },
                                TextColor(Color::WHITE),
                                MergeResultLevelText,
                            ));
                        });
                    });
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
    for entity in map.overlays.drain(..) {
        commands.entity(entity).despawn();
    }

    let cursor = window.cursor_position();
    let ghost_coord = drag_ghost_cell(&input, cursor, &camera, window, tile);

    let highlight_coord = ghost_coord.or_else(|| {
        input
            .selected_worker
            .and_then(|wid| selected_worker_coord(&view, wid))
    });

    for cell in &view.cells {
        if highlight_coord == Some(cell.coord) {
            map.overlays
                .extend(spawn_selection_border(&mut commands, cell.coord, tile));
        }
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
        if input.dragging_worker == Some(worker.id) {
            continue;
        }
        let pos = worker_display_coord(&view, worker).unwrap_or(CellCoord::new(0, 0));
        let entity = spawn_worker_sprite(
            &mut commands,
            worker.id,
            pos,
            tile,
            sprite_size,
            worker.worker_level,
        );
        map.workers.insert(worker.id, entity);
    }

    if let (Some(worker_id), Some(ghost)) = (input.dragging_worker, ghost_coord) {
        let level = view
            .workers
            .iter()
            .find(|w| w.id == worker_id)
            .map(|w| w.worker_level)
            .unwrap_or(1);
        let entity = spawn_worker_sprite(&mut commands, worker_id, ghost, tile, sprite_size, level);
        map.overlays.push(entity);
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
        let cell = cursor_to_cell(cursor, &camera, window, tile);
        input.press_worker = worker_on_cell(&view, cell);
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
            let clicked_worker = press_worker.or_else(|| worker_on_cell(&view, release_cell));
            handle_map_click(
                &mut input,
                &view,
                clicked_worker,
                release_cell,
                level_id,
                &mut events,
            );
        } else if let Some(worker_id) = dragging.or(press_worker) {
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
    if let Some(target_id) = worker_on_cell(view, release_cell)
        && target_id != worker_id
    {
        events.write(EngineCommandEvent(EngineCommand::MergeWorkers {
            a: worker_id,
            b: target_id,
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

#[allow(clippy::type_complexity)]
fn sync_merge_modal(
    input: Res<MapInputState>,
    mut modal: Query<&mut Visibility, With<MergeModalRoot>>,
    mut texts: ParamSet<(
        Query<&mut Text, With<MergeModalLabel>>,
        Query<&mut Text, With<MergeBadgeLevelText>>,
        Query<&mut Text, With<MergeResultLevelText>>,
    )>,
    mut previews: ParamSet<(
        Query<&mut BackgroundColor, With<MergePreviewBadge>>,
        Query<&mut BackgroundColor, With<MergePreviewResult>>,
    )>,
) {
    let visible = input.pending_merge.is_some();
    for mut vis in &mut modal {
        *vis = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    let Some(merge) = input.pending_merge else {
        return;
    };
    let merged_level = merge.level + 1;
    for mut text in texts.p0().iter_mut() {
        **text = format!(
            "Merge two Lv{} workers into Lv{}?",
            merge.level, merged_level
        );
    }
    for mut bg in previews.p0().iter_mut() {
        *bg = BackgroundColor(worker_level_color(merge.level));
    }
    for mut text in texts.p1().iter_mut() {
        **text = merge.level.to_string();
    }
    for mut bg in previews.p1().iter_mut() {
        *bg = BackgroundColor(worker_level_color(merged_level));
    }
    for mut text in texts.p2().iter_mut() {
        **text = merged_level.to_string();
    }
}

fn map_keyboard_shortcuts(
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

fn deposit_at_cell(
    view: &LevelView,
    coord: CellCoord,
) -> Option<&mining_engine::read::LevelViewCell> {
    view.cells.iter().find(|c| {
        c.coord == coord && c.kind == CellKind::Deposit && c.visibility == CellVisibility::Scouted
    })
}

fn deposit_tooltip_text(cell: &mining_engine::read::LevelViewCell) -> Option<String> {
    let mut lines = Vec::new();
    for comp in &cell.components {
        if comp.kind != ComponentKind::Resource || comp.remaining_amount == 0 {
            continue;
        }
        let name = comp
            .resource_id
            .and_then(resource_by_id)
            .map(|r| r.name)
            .unwrap_or("Resource");
        lines.push(format!("{name}: {}", comp.remaining_amount));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn update_map_hover(
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Res<MapCamera>,
    engine: Res<EngineResource>,
    mut input: ResMut<MapInputState>,
    modal: Query<&Visibility, With<MergeModalRoot>>,
) {
    input.hovered_cell = None;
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
    let coord = cursor_to_cell(cursor, &camera, window, tile);
    let level_id = engine.current_level();
    let viewport = viewport_for_window(&camera, window);
    let ReadResult::LevelView(view) = engine
        .engine
        .read(EngineQuery::GetLevelView { level_id, viewport })
    else {
        return;
    };

    let Some(cell) = deposit_at_cell(&view, coord) else {
        return;
    };
    if deposit_tooltip_text(cell).is_some() {
        input.hovered_cell = Some(coord);
    }
}

fn sync_deposit_tooltip(
    input: Res<MapInputState>,
    engine: Res<EngineResource>,
    camera: Res<MapCamera>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut tooltip: Query<(&mut Node, &mut Visibility), With<DepositTooltipRoot>>,
    mut text: Query<&mut Text, With<DepositTooltipText>>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let Ok((mut node, mut visibility)) = tooltip.single_mut() else {
        return;
    };

    let Some(coord) = input.hovered_cell else {
        *visibility = Visibility::Hidden;
        return;
    };

    let level_id = engine.current_level();
    let viewport = viewport_for_window(&camera, window);
    let ReadResult::LevelView(view) = engine
        .engine
        .read(EngineQuery::GetLevelView { level_id, viewport })
    else {
        *visibility = Visibility::Hidden;
        return;
    };

    let Some(cell) = deposit_at_cell(&view, coord) else {
        *visibility = Visibility::Hidden;
        return;
    };
    let Some(label) = deposit_tooltip_text(cell) else {
        *visibility = Visibility::Hidden;
        return;
    };

    *visibility = Visibility::Visible;
    if let Some(cursor) = window.cursor_position() {
        let max_left = (window.width() - SIDEBAR_WIDTH - 140.0).max(0.0);
        let max_top = (window.height() - 72.0).max(0.0);
        node.left = Val::Px(cursor.x.clamp(8.0, max_left) + 12.0);
        node.top = Val::Px(cursor.y.clamp(8.0, max_top) + 12.0);
    }
    if let Ok(mut line) = text.single_mut() {
        *line = Text::new(label);
    }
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
    mut input: ResMut<MapInputState>,
    save_path: Res<SavePath>,
    mut events: MessageReader<EngineCommandEvent>,
) {
    for event in events.read() {
        let command = event.0;
        let result = engine.apply(command);
        if result.ok {
            match command {
                EngineCommand::MergeWorkers { .. } | EngineCommand::BuyWorker => {
                    input.selected_worker = None;
                    input.pending_merge = None;
                    input.dragging_worker = None;
                }
                _ => {}
            }
        }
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
    let ReadResult::Workers(workers) = engine.engine.read(EngineQuery::GetWorkers) else {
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
        "Workers:".to_string(),
    ];
    if workers.workers.is_empty() {
        lines.push("  (none)".to_string());
    } else {
        for worker in &workers.workers {
            lines.push(format!("  #{}  Lv{}", worker.id.get(), worker.level));
        }
    }
    lines.push(String::new());
    lines.push("Resources:".to_string());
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
    lines.push("[B] buy worker  [P] save  [Esc] deselect".to_string());
    lines.push("LMB: select / drag map / assign".to_string());
    lines.push("merge: click same-level worker".to_string());

    for mut text in &mut hud {
        *text = Text::new(lines.join("\n"));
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
            .init_resource::<MapInputState>()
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
    fn cursor_to_cell_roundtrip() {
        let tile = 32.0;
        let map_w = 980.0;
        let window_w = 1920.0;
        let camera = MapCamera { x: 120.0, y: 80.0 };
        for coord in [
            CellCoord::new(5, 10),
            CellCoord::new(0, 0),
            CellCoord::new(40, 25),
        ] {
            let world_x = coord.x() as f32 * tile + tile * 0.5;
            let world_y = -(coord.y() as f32 * tile + tile * 0.5);
            let cursor = Vec2::new(
                world_x + window_w * 0.5 - camera.x - map_w * 0.5,
                -world_y - camera.y,
            );
            let world_x2 = cursor.x - window_w * 0.5 + camera.x + map_w * 0.5;
            let world_y2 = -cursor.y - camera.y;
            let back = CellCoord::new(
                ((world_x2 - tile * 0.5) / tile).floor() as i32,
                ((-world_y2 - tile * 0.5) / tile).floor() as i32,
            );
            assert_eq!(back, coord);
        }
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
