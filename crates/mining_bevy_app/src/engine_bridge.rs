use std::path::PathBuf;

use bevy::prelude::*;
use mining_engine::{EngineCommand, EngineEvent, GameEngine};
use mining_persistence_sqlite::PersistenceAdapter;

use crate::engine_resource::EngineResource;
use crate::screens::game::input::MapInputState;

#[derive(Resource, Clone)]
pub(crate) struct SavePath(pub(crate) PathBuf);

impl Default for SavePath {
    fn default() -> Self {
        Self(std::env::temp_dir().join("ai_mines_autosave.sqlite"))
    }
}

/// A command originating from input/UI, to be applied to the engine by
/// [`dispatch_engine_commands`]. This is the only way game state may change.
#[derive(Event, Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EngineCommandEvent(pub(crate) EngineCommand);

impl EngineCommandEvent {
    pub(crate) fn new(command: EngineCommand) -> Self {
        Self(command)
    }

    pub(crate) fn command(&self) -> EngineCommand {
        self.0
    }
}

/// Set to `true` whenever an applied command (or tick) changed engine state.
/// Consumers (map render, HUD) use this to avoid redundant work, and it is
/// cleared at the end of every frame by [`clear_engine_dirty`].
/// Starts `true` so the first frame renders the HUD/map without waiting for
/// the first tick.
#[derive(Resource)]
pub(crate) struct EngineDirty(pub(crate) bool);

impl Default for EngineDirty {
    fn default() -> Self {
        Self(true)
    }
}

/// Drives [`tick_loop`]: fires once per real second, independent of frame
/// rate, so `EngineCommand::Tick` is actually dispatched (a single frame's
/// `delta_secs()` is typically well under 1s and would otherwise floor to 0).
#[derive(Resource)]
pub(crate) struct TickTimer(pub(crate) Timer);

impl Default for TickTimer {
    fn default() -> Self {
        Self(Timer::from_seconds(1.0, TimerMode::Repeating))
    }
}

pub(crate) fn dispatch_engine_commands(
    mut engine: ResMut<EngineResource>,
    mut input: ResMut<MapInputState>,
    save_path: Res<SavePath>,
    mut dirty: ResMut<EngineDirty>,
    mut events: MessageReader<EngineCommandEvent>,
) {
    for event in events.read() {
        let command = event.command();
        let result = engine.apply(command);
        if result.ok {
            dirty.0 = true;
            match command {
                EngineCommand::MergeWorkers { .. } | EngineCommand::BuyWorker => {
                    input.selected_worker = None;
                    input.pending_merge = None;
                    input.dragging_worker = None;
                }
                _ => {}
            }
        } else {
            warn!("engine command failed: {:?} -> {:?}", command, result.error);
        }
        handle_engine_events(&engine, &save_path, &result.events);
    }
}

pub(crate) fn tick_loop(
    time: Option<Res<Time>>,
    mut timer: ResMut<TickTimer>,
    mut engine: ResMut<EngineResource>,
    save_path: Res<SavePath>,
    mut dirty: ResMut<EngineDirty>,
) {
    let Some(time) = time else {
        return;
    };
    timer.0.tick(time.delta());
    let ticks = timer.0.times_finished_this_tick() as u64;
    if ticks == 0 {
        return;
    }
    let result = engine.apply(EngineCommand::Tick {
        ticks_passed: ticks,
    });
    if result.ok {
        dirty.0 = true;
    }
    handle_engine_events(&engine, &save_path, &result.events);
}

/// Resets the dirty flag at the very end of the frame, once all consumers
/// (map render, HUD) have had a chance to react to it.
pub(crate) fn clear_engine_dirty(mut dirty: ResMut<EngineDirty>) {
    dirty.0 = false;
}

pub(crate) fn handle_engine_events(
    engine: &EngineResource,
    save_path: &SavePath,
    events: &[EngineEvent],
) {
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
    use crate::engine_resource::EngineResource;
    use mining_engine::{EngineQuery, GameEngine, ReadResult};
    use mining_shared::ids::ResourceId;

    #[test]
    fn input_dispatches_command() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(EngineResource::new())
            .insert_resource(SavePath::default())
            .init_resource::<MapInputState>()
            .init_resource::<EngineDirty>()
            .add_message::<EngineCommandEvent>()
            .add_systems(Update, dispatch_engine_commands);
        app.world_mut()
            .write_message(EngineCommandEvent::new(EngineCommand::Save));
        app.world_mut()
            .write_message(EngineCommandEvent::new(EngineCommand::BuyStorage {
                resource_id: ResourceId::new(1),
            }));
        app.update();
        let engine = app.world().resource::<EngineResource>();
        let ReadResult::Storages(storages) = engine.engine.read(EngineQuery::GetStorages) else {
            panic!("wrong read result");
        };
        assert_eq!(storages.len(), 13);
        assert!(app.world().resource::<EngineDirty>().0);
    }

    #[test]
    fn tick_loop_fires_once_per_second() {
        // Deliberately do not add `MinimalPlugins`/`TimePlugin`: that plugin
        // drives `Time` from the real wall clock every `app.update()`, which
        // would clobber our manual `advance_by` calls below and make this
        // test flaky. `App::default()` already wires up the `Main`/`Update`
        // schedules (see `MainSchedulePlugin`), so a bare `Time` resource is
        // enough to drive `tick_loop` deterministically.
        let mut app = App::new();
        app.insert_resource(Time::<()>::default())
            .insert_resource(EngineResource::new())
            .insert_resource(SavePath::default())
            .init_resource::<EngineDirty>()
            .init_resource::<TickTimer>()
            .add_systems(Update, tick_loop);

        // Sub-second frames must not trigger a tick.
        for _ in 0..5 {
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(std::time::Duration::from_millis(16));
            app.update();
        }
        let engine = app.world().resource::<EngineResource>();
        let ReadResult::GameTime(time) = engine.engine.read(EngineQuery::GetGameTime) else {
            panic!("wrong read result");
        };
        assert_eq!(time.tick.0, 0);

        // Crossing the 1s mark must trigger exactly one tick.
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_millis(920));
        app.update();

        let engine = app.world().resource::<EngineResource>();
        let ReadResult::GameTime(time) = engine.engine.read(EngineQuery::GetGameTime) else {
            panic!("wrong read result");
        };
        assert_eq!(time.tick.0, 1);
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
