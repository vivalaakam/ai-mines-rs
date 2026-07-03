use std::ops::{Deref, DerefMut};

use bevy::prelude::Resource;
use mining_engine::{
    ApplyResult, EngineCommand, GameEngine, GameEngineImpl,
    state::{BalanceConfig, NewGameConfig, RulesConfig},
};
use mining_shared::ids::LevelId;

/// Wraps the game engine instance. All game-state mutation must go through
/// [`EngineResource::apply`]; reads must go through [`GameEngine::read`]
/// (available via `Deref<Target = GameEngineImpl>`). No game logic lives in
/// `mining_bevy_app` — this crate only translates bevy input/output to/from
/// `mining_engine` commands and queries.
#[derive(Resource)]
pub(crate) struct EngineResource {
    pub(crate) engine: GameEngineImpl,
}

impl EngineResource {
    pub(crate) fn new() -> Self {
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

    pub(crate) fn apply(&mut self, command: EngineCommand) -> ApplyResult {
        self.engine.apply(command)
    }

    pub(crate) fn current_level(&self) -> LevelId {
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
