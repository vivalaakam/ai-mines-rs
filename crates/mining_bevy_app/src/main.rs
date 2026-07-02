use std::{
    ops::{Deref, DerefMut},
    path::PathBuf,
};

use bevy::prelude::*;
use mining_engine::{
    ApplyResult, EngineCommand, EngineEvent, EngineQuery, GameEngine, GameEngineImpl, ReadResult,
    state::{BalanceConfig, NewGameConfig},
};
use mining_persistence_sqlite::PersistenceAdapter;
use mining_shared::ids::{CellId, LevelId, ResourceId, WorkerId};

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
                allow_worker_reassignment_during_shift: true,
                balance: BalanceConfig::default(),
            }),
        }
    }

    fn apply(&mut self, command: EngineCommand) -> ApplyResult {
        self.engine.apply(command)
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

#[derive(Component)]
struct CellSprite;

#[derive(Component, Clone, Copy)]
struct CellEntity {
    cell_id: CellId,
}

#[derive(Component)]
struct UiPanel;

#[derive(Component, Clone, Copy)]
enum UiAction {
    BuyWorker,
    MergeWorkers { a: WorkerId, b: WorkerId },
    BuyStorage { resource_id: ResourceId },
}

#[derive(Event, Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineCommandEvent(pub EngineCommand);

pub struct MiningAppPlugin;

impl Plugin for MiningAppPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(EngineResource::new())
            .insert_resource(SavePath::default())
            .add_message::<EngineCommandEvent>()
            .add_systems(Startup, (setup_camera, spawn_cells, spawn_ui))
            .add_systems(
                Update,
                (
                    keyboard_input_to_commands,
                    mouse_click_to_commands,
                    ui_action_to_commands,
                    dispatch_engine_commands,
                    tick_loop,
                    refresh_ui,
                ),
            );
    }
}

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(MiningAppPlugin)
        .run();
}

fn setup_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}

fn spawn_cells(mut commands: Commands, engine: Res<EngineResource>) {
    let ReadResult::LevelOverview(level) = engine.engine.read(EngineQuery::GetLevelOverview {
        level_id: LevelId::new(1),
    }) else {
        return;
    };
    let half = level.size as f32 / 2.0;
    for y in 0..level.size.min(16) {
        for x in 0..level.size.min(16) {
            let color = if (x as i32, y as i32) == (level.start_cell.x(), level.start_cell.y()) {
                Color::srgb(0.15, 0.65, 0.35)
            } else if (x + y) % 3 == 0 {
                Color::srgb(0.55, 0.50, 0.42)
            } else {
                Color::srgb(0.20, 0.22, 0.24)
            };
            commands.spawn((
                Sprite {
                    color,
                    custom_size: Some(Vec2::splat(14.0)),
                    ..Default::default()
                },
                Transform::from_xyz((x as f32 - half) * 16.0, (y as f32 - half) * 16.0, 0.0),
                CellSprite,
                CellEntity {
                    cell_id: CellId::new(y * level.size + x),
                },
            ));
        }
    }
}

fn spawn_ui(mut commands: Commands) {
    commands.spawn((Name::new("resources-workers-storages-orders"), UiPanel));
    commands.spawn((Name::new("buy-worker"), UiAction::BuyWorker));
    commands.spawn((
        Name::new("merge-workers"),
        UiAction::MergeWorkers {
            a: WorkerId::new(0),
            b: WorkerId::new(1),
        },
    ));
    commands.spawn((
        Name::new("buy-stone-storage"),
        UiAction::BuyStorage {
            resource_id: ResourceId::new(1),
        },
    ));
}

fn keyboard_input_to_commands(
    keyboard: Option<Res<ButtonInput<KeyCode>>>,
    mut events: MessageWriter<EngineCommandEvent>,
) {
    let Some(keyboard) = keyboard else {
        return;
    };
    if keyboard.just_pressed(KeyCode::Space) {
        events.write(EngineCommandEvent(EngineCommand::FastForwardToShiftEnd));
    }
    if keyboard.just_pressed(KeyCode::Enter) {
        events.write(EngineCommandEvent(EngineCommand::StartNextShift));
    }
    if keyboard.just_pressed(KeyCode::KeyS) {
        events.write(EngineCommandEvent(EngineCommand::BuyStorage {
            resource_id: ResourceId::new(1),
        }));
    }
}

fn mouse_click_to_commands(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    cells: Query<&CellEntity, With<CellSprite>>,
    mut events: MessageWriter<EngineCommandEvent>,
) {
    let Some(mouse) = mouse else {
        return;
    };
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    if let Some(cell) = cells.iter().next() {
        events.write(EngineCommandEvent(EngineCommand::DevelopCell {
            cell_id: cell.cell_id,
        }));
    }
}

fn ui_action_to_commands(
    actions: Query<&UiAction, Added<UiAction>>,
    mut events: MessageWriter<EngineCommandEvent>,
) {
    for action in &actions {
        let command = match *action {
            UiAction::BuyWorker => EngineCommand::BuyWorker,
            UiAction::MergeWorkers { a, b } => EngineCommand::MergeWorkers { a, b },
            UiAction::BuyStorage { resource_id } => EngineCommand::BuyStorage { resource_id },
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

fn refresh_ui(engine: Res<EngineResource>, mut panels: Query<&mut Name, With<UiPanel>>) {
    let ReadResult::Money(money) = engine.engine.read(EngineQuery::GetMoney) else {
        return;
    };
    for mut name in &mut panels {
        *name = Name::new(format!("money:{}", money.get()));
    }
}

fn handle_engine_events(engine: &EngineResource, save_path: &SavePath, events: &[EngineEvent]) {
    if events
        .iter()
        .any(|event| matches!(event, EngineEvent::AutosaveRequested { .. }))
    {
        let _ = PersistenceAdapter::save(&engine.engine.export_state(), &save_path.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::app::ScheduleRunnerPlugin;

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
            .write_message(EngineCommandEvent(EngineCommand::FastForwardToShiftEnd));
        app.world_mut()
            .write_message(EngineCommandEvent(EngineCommand::BuyStorage {
                resource_id: ResourceId::new(1),
            }));
        app.update();
        let engine = app.world().resource::<EngineResource>();
        let ReadResult::Storages(storages) = engine.engine.read(EngineQuery::GetStorages) else {
            panic!("wrong read result");
        };
        assert_eq!(storages.len(), 1);
    }

    #[test]
    fn click_maps_to_develop_cell_command() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<EngineCommandEvent>()
            .init_resource::<ButtonInput<MouseButton>>()
            .add_systems(Update, mouse_click_to_commands);
        app.world_mut().spawn((
            CellSprite,
            CellEntity {
                cell_id: CellId::new(42),
            },
        ));
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.update();
        let messages = app.world().resource::<Messages<EngineCommandEvent>>();
        let mut cursor = messages.get_cursor();
        let collected: Vec<_> = cursor.read(messages).copied().collect();
        assert_eq!(
            collected,
            vec![EngineCommandEvent(EngineCommand::DevelopCell {
                cell_id: CellId::new(42)
            })]
        );
    }

    #[test]
    fn autosave_event_writes_sqlite_file() {
        let path = std::env::temp_dir().join(format!(
            "ai_mines_bevy_autosave_{}.sqlite",
            std::process::id()
        ));
        let mut engine = EngineResource::new();
        let result = engine.apply(EngineCommand::FastForwardToShiftEnd);
        handle_engine_events(&engine, &SavePath(path.clone()), &result.events);
        assert!(path.exists());
        let _ = std::fs::remove_file(path);
    }
}
