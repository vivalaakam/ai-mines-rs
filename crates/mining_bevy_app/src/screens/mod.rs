use bevy::prelude::*;

pub(crate) mod game;

/// Top-level application screen. Currently there is a single `InGame`
/// screen; future screens (main menu, settings, ...) are added here as new
/// enum variants plus a sibling module under `screens/`, each with its own
/// `Plugin` registered from [`ScreensPlugin`].
#[derive(States, Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum AppScreen {
    #[default]
    InGame,
}

pub(crate) struct ScreensPlugin;

impl Plugin for ScreensPlugin {
    fn build(&self, app: &mut App) {
        app.init_state::<AppScreen>()
            .add_plugins(game::GameScreenPlugin);
    }
}
