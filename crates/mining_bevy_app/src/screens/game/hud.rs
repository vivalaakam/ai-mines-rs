use bevy::prelude::*;
use mining_engine::{EngineCommand, EngineQuery, GameEngine, ReadResult};

use crate::engine_bridge::{EngineCommandEvent, EngineDirty};
use crate::engine_resource::EngineResource;
use crate::screens::AppScreen;

use super::camera::SIDEBAR_WIDTH;

#[derive(Component)]
pub(crate) struct HudText;

#[derive(Component, Clone, Copy)]
pub(crate) enum UiAction {
    BuyWorker,
    AcceptFirstOrder,
    Descend,
}

/// Spawns the sidebar `Node` as a child of the game root layout row (see
/// `screens::game::mod::spawn_game_screen`).
pub(crate) fn spawn_hud(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Node {
                width: Val::Px(SIDEBAR_WIDTH),
                height: Val::Percent(100.0),
                flex_shrink: 0.0,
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

pub(crate) fn spawn_ui_actions(mut commands: Commands) {
    commands.spawn((
        Name::new("buy-worker"),
        UiAction::BuyWorker,
        DespawnOnExit(AppScreen::InGame),
    ));
    commands.spawn((
        Name::new("accept-order"),
        UiAction::AcceptFirstOrder,
        DespawnOnExit(AppScreen::InGame),
    ));
    commands.spawn((
        Name::new("descend"),
        UiAction::Descend,
        DespawnOnExit(AppScreen::InGame),
    ));
}

pub(crate) fn ui_action_to_commands(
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
        events.write(EngineCommandEvent::new(command));
    }
}

pub(crate) fn refresh_hud(
    engine: Res<EngineResource>,
    dirty: Res<EngineDirty>,
    mut hud: Query<&mut Text, With<HudText>>,
) {
    if !dirty.0 {
        return;
    }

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
