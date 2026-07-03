use bevy::prelude::*;
use mining_engine::EngineCommand;

use crate::engine_bridge::EngineCommandEvent;
use crate::screens::AppScreen;

use super::input::MapInputState;
use super::map::worker_level_color;

#[derive(Component)]
pub(crate) struct MergeModalRoot;

#[derive(Component)]
pub(crate) struct MergeModalLabel;

#[derive(Component)]
pub(crate) struct MergePreviewBadge {
    #[expect(dead_code)]
    side: MergePreviewSide,
}

#[derive(Component)]
pub(crate) struct MergePreviewResult;

#[derive(Component)]
pub(crate) struct MergeBadgeLevelText;

#[derive(Component)]
pub(crate) struct MergeResultLevelText;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MergePreviewSide {
    A,
    B,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MergeModalAction {
    Yes,
    No,
}

pub(crate) fn spawn_merge_modal(mut commands: Commands) {
    commands
        .spawn((
            MergeModalRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Visibility::Hidden,
            GlobalZIndex(100),
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.5)),
            DespawnOnExit(AppScreen::InGame),
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(16.0)),
                    row_gap: Val::Px(12.0),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.12, 0.12, 0.14)),
                BorderColor::all(Color::srgb(0.45, 0.45, 0.5)),
            ))
            .with_children(|panel| {
                panel.spawn((
                    Text::new("Merge workers?"),
                    TextFont {
                        font_size: FontSize::Px(16.0),
                        ..default()
                    },
                    TextColor(Color::WHITE),
                    MergeModalLabel,
                ));
                panel
                    .spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(16.0),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        for side in [MergePreviewSide::A, MergePreviewSide::B] {
                            row.spawn((
                                Node {
                                    width: Val::Px(52.0),
                                    height: Val::Px(52.0),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border: UiRect::all(Val::Px(2.0)),
                                    ..default()
                                },
                                BackgroundColor(worker_level_color(1)),
                                BorderColor::all(Color::srgb(0.9, 0.9, 0.95)),
                                MergePreviewBadge { side },
                            ))
                            .with_children(|badge| {
                                badge.spawn((
                                    Text::new("1"),
                                    TextFont {
                                        font_size: FontSize::Px(20.0),
                                        ..default()
                                    },
                                    TextColor(Color::WHITE),
                                    MergeBadgeLevelText,
                                ));
                            });
                            if side == MergePreviewSide::A {
                                row.spawn((
                                    Text::new("+"),
                                    TextFont {
                                        font_size: FontSize::Px(22.0),
                                        ..default()
                                    },
                                    TextColor(Color::srgb(0.75, 0.75, 0.8)),
                                ));
                            }
                        }
                        row.spawn((
                            Text::new("→"),
                            TextFont {
                                font_size: FontSize::Px(22.0),
                                ..default()
                            },
                            TextColor(Color::srgb(0.75, 0.75, 0.8)),
                        ));
                        row.spawn((
                            Node {
                                width: Val::Px(52.0),
                                height: Val::Px(52.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(Val::Px(2.0)),
                                ..default()
                            },
                            BackgroundColor(worker_level_color(2)),
                            BorderColor::all(Color::srgb(1.0, 0.9, 0.35)),
                            MergePreviewResult,
                        ))
                        .with_children(|badge| {
                            badge.spawn((
                                Text::new("2"),
                                TextFont {
                                    font_size: FontSize::Px(20.0),
                                    ..default()
                                },
                                TextColor(Color::WHITE),
                                MergeResultLevelText,
                            ));
                        });
                    });
                panel
                    .spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(12.0),
                        ..default()
                    })
                    .with_children(|row| {
                        for (label, action, color) in [
                            ("Yes", MergeModalAction::Yes, Color::srgb(0.24, 0.55, 0.28)),
                            ("No", MergeModalAction::No, Color::srgb(0.55, 0.24, 0.24)),
                        ] {
                            row.spawn((
                                Button,
                                action,
                                Node {
                                    padding: UiRect::axes(Val::Px(20.0), Val::Px(8.0)),
                                    ..default()
                                },
                                BackgroundColor(color),
                            ))
                            .with_children(|btn| {
                                btn.spawn((
                                    Text::new(label),
                                    TextFont {
                                        font_size: FontSize::Px(14.0),
                                        ..default()
                                    },
                                    TextColor(Color::WHITE),
                                ));
                            });
                        }
                    });
            });
        });
}

pub(crate) fn merge_modal_clicks(
    mut input: ResMut<MapInputState>,
    mut events: MessageWriter<EngineCommandEvent>,
    interaction: Query<(&Interaction, &MergeModalAction), Changed<Interaction>>,
) {
    for (state, action) in &interaction {
        if *state != Interaction::Pressed {
            continue;
        }
        let Some(merge) = input.pending_merge.take() else {
            continue;
        };
        if *action == MergeModalAction::Yes {
            events.write(EngineCommandEvent::new(EngineCommand::MergeWorkers {
                a: merge.worker_a,
                b: merge.worker_b,
            }));
            input.selected_worker = None;
        }
    }
}

#[allow(clippy::type_complexity)]
pub(crate) fn sync_merge_modal(
    input: Res<MapInputState>,
    mut modal: Query<&mut Visibility, With<MergeModalRoot>>,
    mut texts: ParamSet<(
        Query<&mut Text, With<MergeModalLabel>>,
        Query<&mut Text, With<MergeBadgeLevelText>>,
        Query<&mut Text, With<MergeResultLevelText>>,
    )>,
    mut previews: ParamSet<(
        Query<&mut BackgroundColor, With<MergePreviewBadge>>,
        Query<&mut BackgroundColor, With<MergePreviewResult>>,
    )>,
) {
    let visible = input.pending_merge.is_some();
    for mut vis in &mut modal {
        *vis = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    let Some(merge) = input.pending_merge else {
        return;
    };
    let merged_level = merge.level + 1;
    for mut text in texts.p0().iter_mut() {
        **text = format!(
            "Merge two Lv{} workers into Lv{}?",
            merge.level, merged_level
        );
    }
    for mut bg in previews.p0().iter_mut() {
        *bg = BackgroundColor(worker_level_color(merge.level));
    }
    for mut text in texts.p1().iter_mut() {
        **text = merge.level.to_string();
    }
    for mut bg in previews.p1().iter_mut() {
        *bg = BackgroundColor(worker_level_color(merged_level));
    }
    for mut text in texts.p2().iter_mut() {
        **text = merged_level.to_string();
    }
}
