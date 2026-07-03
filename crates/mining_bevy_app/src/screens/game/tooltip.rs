use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use mining_shared::cell::ComponentKind;
use mining_shared::resources::resource_by_id;

use crate::screens::AppScreen;

use super::cache::LevelViewCache;
use super::camera::{MapCamera, SIDEBAR_WIDTH, cursor_to_cell};
use super::input::MapInputState;
use super::map::deposit_at_cell;

#[derive(Component)]
pub(crate) struct DepositTooltipRoot;

#[derive(Component)]
pub(crate) struct DepositTooltipText;

pub(crate) fn spawn_deposit_tooltip(mut commands: Commands) {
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
            DespawnOnExit(AppScreen::InGame),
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

pub(crate) fn update_map_hover(
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Res<MapCamera>,
    cache: Res<LevelViewCache>,
    mut input: ResMut<MapInputState>,
    modal: Query<&Visibility, With<super::merge_modal::MergeModalRoot>>,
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
    let Some(view) = cache.view.as_ref() else {
        return;
    };

    let tile = cache.tile;
    let coord = cursor_to_cell(cursor, &camera, window, tile);

    let Some(cell) = deposit_at_cell(view, coord) else {
        return;
    };
    if deposit_tooltip_text(cell).is_some() {
        input.hovered_cell = Some(coord);
    }
}

pub(crate) fn sync_deposit_tooltip(
    input: Res<MapInputState>,
    cache: Res<LevelViewCache>,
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

    let Some(view) = cache.view.as_ref() else {
        *visibility = Visibility::Hidden;
        return;
    };

    let Some(cell) = deposit_at_cell(view, coord) else {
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
