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

const TILE_SIZE: f32 = 16.0;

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
    drag_origin: Option<Vec2>,
    drag_camera: Option<Vec2>,
}

impl Default for MapCamera {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            drag_origin: None,
            drag_camera: None,
        }
    }
}

#[derive(Resource, Default)]
struct WorkerDrag {
    worker_id: Option<WorkerId>,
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
struct HudRoot;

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
            .init_resource::<WorkerDrag>()
            .init_resource::<MapEntities>()
            .add_message::<EngineCommandEvent>()
            .add_systems(Startup, (setup_camera, spawn_hud, spawn_ui_actions))
            .add_systems(
                Update,
                (
                    camera_controls,
                    keyboard_input_to_commands,
                    map_pointer_input,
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
    commands.spawn((
        HudRoot,
        Text2d::new("loading…"),
        TextFont {
            font_size: FontSize::Px(14.0),
            ..default()
        },
        TextColor(Color::srgb(0.92, 0.92, 0.95)),
        Transform::from_xyz(-380.0, 320.0, 10.0),
    ));
}

fn spawn_ui_actions(mut commands: Commands) {
    commands.spawn((Name::new("buy-worker"), UiAction::BuyWorker));
    commands.spawn((Name::new("accept-order"), UiAction::AcceptFirstOrder));
    commands.spawn((Name::new("descend"), UiAction::Descend));
}

fn viewport_for_window(camera: &MapCamera, window: &Window) -> Viewport {
    let w = ((window.width() / TILE_SIZE).ceil() as u32).clamp(20, 64);
    let h = ((window.height() / TILE_SIZE).ceil() as u32).clamp(15, 48);
    Viewport {
        x: (camera.x / TILE_SIZE).floor() as i32,
        y: (camera.y / TILE_SIZE).floor() as i32,
        width: w,
        height: h,
    }
}

fn cell_world_pos(coord: CellCoord) -> Vec3 {
    Vec3::new(
        coord.x() as f32 * TILE_SIZE + TILE_SIZE * 0.5,
        coord.y() as f32 * TILE_SIZE + TILE_SIZE * 0.5,
        0.0,
    )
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
    drag: Res<WorkerDrag>,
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
                    custom_size: Some(Vec2::splat(TILE_SIZE - 1.0)),
                    ..default()
                },
                Transform::from_translation(cell_world_pos(cell.coord)),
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
        let color = if drag.worker_id == Some(worker.id) {
            Color::srgb(1.0, 0.85, 0.2)
        } else {
            Color::srgb(0.2, 0.55, 0.95)
        };
        let entity = commands
            .spawn((
                Sprite {
                    color,
                    custom_size: Some(Vec2::splat(TILE_SIZE * 0.55)),
                    ..default()
                },
                Transform::from_translation(cell_world_pos(pos).with_z(1.0)),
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
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut motion: Option<MessageReader<bevy::input::mouse::MouseMotion>>,
    mut camera: ResMut<MapCamera>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut cam: Query<&mut Transform, With<Camera2d>>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let speed = 240.0;
    if let Some(keyboard) = keyboard {
        let dt = 1.0 / 60.0;
        if keyboard.pressed(KeyCode::ArrowLeft) || keyboard.pressed(KeyCode::KeyA) {
            camera.x -= speed * dt;
        }
        if keyboard.pressed(KeyCode::ArrowRight) || keyboard.pressed(KeyCode::KeyD) {
            camera.x += speed * dt;
        }
        if keyboard.pressed(KeyCode::ArrowUp) || keyboard.pressed(KeyCode::KeyW) {
            camera.y -= speed * dt;
        }
        if keyboard.pressed(KeyCode::ArrowDown) || keyboard.pressed(KeyCode::KeyS) {
            camera.y += speed * dt;
        }
    }

    if let Some(ref mouse) = mouse {
        if mouse.just_pressed(MouseButton::Right) {
            camera.drag_origin = window.cursor_position();
            camera.drag_camera = Some(Vec2::new(camera.x, camera.y));
        }
        if mouse.just_released(MouseButton::Right) {
            camera.drag_origin = None;
            camera.drag_camera = None;
        }
    }
    if let (Some(mouse), Some(motion)) = (mouse.as_ref(), motion.as_mut()) {
        for ev in motion.read() {
            if mouse.pressed(MouseButton::Middle) {
                camera.x -= ev.delta.x;
                camera.y += ev.delta.y;
            }
        }
    }

    if let (true, Some(origin), Some(cam_start), Some(cursor)) = (
        camera.drag_origin.is_some(),
        camera.drag_origin,
        camera.drag_camera,
        window.cursor_position(),
    ) {
        let delta = origin - cursor;
        camera.x = cam_start.x + delta.x;
        camera.y = cam_start.y - delta.y;
    }

    clamp_camera(&mut camera, window);
    if let Ok(mut transform) = cam.single_mut() {
        transform.translation = Vec3::new(
            camera.x + window.width() * 0.5,
            camera.y + window.height() * 0.5,
            0.0,
        );
    }
}

fn clamp_camera(camera: &mut MapCamera, window: &Window) {
    camera.x = camera.x.max(0.0);
    camera.y = camera.y.max(0.0);
    let max_x = 256.0 * TILE_SIZE - window.width();
    let max_y = 256.0 * TILE_SIZE - window.height();
    if max_x > 0.0 {
        camera.x = camera.x.min(max_x);
    }
    if max_y > 0.0 {
        camera.y = camera.y.min(max_y);
    }
}

fn map_pointer_input(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Res<MapCamera>,
    engine: Res<EngineResource>,
    mut drag: ResMut<WorkerDrag>,
    mut events: MessageWriter<EngineCommandEvent>,
) {
    let Some(mouse) = mouse else {
        return;
    };
    let Ok(window) = window.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let world = Vec2::new(camera.x + cursor.x, camera.y + (window.height() - cursor.y));
    let cell = CellCoord::new(
        (world.x / TILE_SIZE).floor() as i32,
        (world.y / TILE_SIZE).floor() as i32,
    );
    let level_id = engine.current_level();
    let viewport = viewport_for_window(&camera, window);
    let ReadResult::LevelView(view) = engine
        .engine
        .read(EngineQuery::GetLevelView { level_id, viewport })
    else {
        return;
    };

    if mouse.just_pressed(MouseButton::Left) {
        if let Some(worker) = worker_at_cell(&view, cell) {
            drag.worker_id = Some(worker.id);
            return;
        }
        if let Some(deposit) = deposit_at_cell(&view, cell)
            && let Some(worker_id) = drag.worker_id.take()
        {
            events.write(EngineCommandEvent(EngineCommand::AssignWorkerToDeposit {
                worker_id,
                level_id,
                target_cell_id: deposit.id,
            }));
        }
    }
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

fn refresh_hud(engine: Res<EngineResource>, mut hud: Query<&mut Text2d, With<HudRoot>>) {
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
    let level_id = engine.current_level();
    let ReadResult::LevelOverview(level) = engine
        .engine
        .read(EngineQuery::GetLevelOverview { level_id })
    else {
        return;
    };
    for mut text in &mut hud {
        **text = format!(
            "tick:{}  money:{}  L{} depth:{}  workers:{}  orders:{}/{}  stairs:{}  [B]buy [P]save [R-drag]pan LMB:worker→deposit",
            summary.tick.get(),
            summary.money.get(),
            level_id.get(),
            level.depth,
            summary.worker_count,
            active.orders.len(),
            available.orders.len(),
            if level.stairs_reachable { "ok" } else { "no" },
        );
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
