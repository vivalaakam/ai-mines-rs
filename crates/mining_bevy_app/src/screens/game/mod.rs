use bevy::prelude::*;

pub(crate) mod cache;
pub(crate) mod camera;
pub(crate) mod hud;
pub(crate) mod input;
pub(crate) mod map;
pub(crate) mod merge_modal;
pub(crate) mod tooltip;

use crate::engine_bridge::{
    EngineCommandEvent, EngineDirty, SavePath, TickTimer, clear_engine_dirty,
    dispatch_engine_commands, tick_loop,
};
use crate::engine_resource::EngineResource;
use crate::screens::AppScreen;

use cache::{LevelViewCache, update_level_view_cache};
use camera::{MapCamera, camera_controls, center_camera_on_start};
use hud::{refresh_hud, spawn_hud, spawn_ui_actions, ui_action_to_commands};
use input::{MapInputState, keyboard_input_to_commands, map_interaction, map_keyboard_shortcuts};
use map::{MapEntities, sync_level_view};
use merge_modal::{merge_modal_clicks, spawn_merge_modal, sync_merge_modal};
use tooltip::{spawn_deposit_tooltip, sync_deposit_tooltip, update_map_hover};

/// Ordered stages of the per-frame game update: input is read and turned
/// into engine commands, commands (and the tick) are applied to the engine,
/// the level-view cache is refreshed once, and finally render/UI systems
/// consume the (possibly unchanged) cache. Systems within a stage that do
/// not depend on each other run in parallel.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
enum GameSet {
    Input,
    Dispatch,
    Tick,
    Cache,
    Render,
    Ui,
    PostFrame,
}

/// Root marker for entities spawned when entering [`AppScreen::InGame`].
#[derive(Component)]
struct GameRoot;

pub(crate) struct GameScreenPlugin;

impl Plugin for GameScreenPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(EngineResource::new())
            .insert_resource(SavePath::default())
            .init_resource::<MapCamera>()
            .init_resource::<MapInputState>()
            .init_resource::<MapEntities>()
            .init_resource::<LevelViewCache>()
            .init_resource::<EngineDirty>()
            .init_resource::<TickTimer>()
            .add_message::<EngineCommandEvent>()
            .configure_sets(
                Update,
                (
                    GameSet::Input,
                    GameSet::Dispatch,
                    GameSet::Tick,
                    GameSet::Cache,
                    GameSet::Render,
                    GameSet::Ui,
                    GameSet::PostFrame,
                )
                    .chain()
                    .run_if(in_state(AppScreen::InGame)),
            )
            .add_systems(
                OnEnter(AppScreen::InGame),
                (
                    spawn_game_screen,
                    spawn_deposit_tooltip,
                    spawn_merge_modal,
                    spawn_ui_actions,
                    center_camera_on_start,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    camera_controls,
                    map_interaction,
                    update_map_hover,
                    merge_modal_clicks,
                    sync_merge_modal.after(merge_modal_clicks),
                    keyboard_input_to_commands,
                    map_keyboard_shortcuts,
                    ui_action_to_commands,
                )
                    .in_set(GameSet::Input),
            )
            .add_systems(Update, dispatch_engine_commands.in_set(GameSet::Dispatch))
            .add_systems(Update, tick_loop.in_set(GameSet::Tick))
            .add_systems(Update, update_level_view_cache.in_set(GameSet::Cache))
            .add_systems(
                Update,
                (sync_level_view, sync_deposit_tooltip).in_set(GameSet::Render),
            )
            .add_systems(Update, refresh_hud.in_set(GameSet::Ui))
            .add_systems(Update, clear_engine_dirty.in_set(GameSet::PostFrame));
    }
}

fn spawn_game_screen(mut commands: Commands) {
    commands.spawn((Camera2d, DespawnOnExit(AppScreen::InGame)));

    commands
        .spawn((
            GameRoot,
            DespawnOnExit(AppScreen::InGame),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Row,
                ..default()
            },
        ))
        .with_children(|root| {
            // Transparent placeholder that reserves layout space for the
            // world-space map render (the 2D camera/sprites are not part of
            // the UI tree); its width always matches `map_area_width()`.
            root.spawn(Node {
                flex_grow: 1.0,
                flex_shrink: 1.0,
                height: Val::Percent(100.0),
                ..default()
            });
            spawn_hud(root);
        });
}
