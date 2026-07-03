use bevy::prelude::*;
use bevy::window::{MonitorSelection, WindowMode, WindowPlugin};

mod engine_bridge;
mod engine_resource;
mod screens;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                mode: WindowMode::BorderlessFullscreen(MonitorSelection::Primary),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(screens::ScreensPlugin)
        .run();
}

#[cfg(test)]
mod tests {
    use bevy::app::ScheduleRunnerPlugin;
    use bevy::prelude::*;

    #[test]
    fn app_starts_headless_without_panic() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins.set(ScheduleRunnerPlugin::run_once()))
            .add_plugins(bevy::state::app::StatesPlugin)
            .add_plugins(crate::screens::ScreensPlugin);
        app.update();
    }
}
