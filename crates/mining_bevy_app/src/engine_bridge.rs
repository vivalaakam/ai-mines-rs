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
        }
        handle_engine_events(&engine, &save_path, &result.events);
    }
}

pub(crate) fn tick_loop(
    time: Option<Res<Time>>,
    mut engine: ResMut<EngineResource>,
    save_path: Res<SavePath>,
    mut dirty: ResMut<EngineDirty>,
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
