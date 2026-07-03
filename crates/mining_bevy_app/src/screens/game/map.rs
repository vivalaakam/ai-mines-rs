use std::collections::HashMap;

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use mining_engine::LevelView;
use mining_shared::{
    cell::{CellAccessibility, CellKind, CellVisibility, ComponentKind},
    ids::{CellId, ResourceId, WorkerId},
    resources::resource_color,
    types::CellCoord,
};

use crate::engine_bridge::EngineDirty;

use super::cache::LevelViewCache;
use super::camera::{MapCamera, cell_world_pos, cursor_to_cell};
use super::input::MapInputState;

#[derive(Component)]
#[expect(dead_code)]
pub(crate) struct MapCell {
    pub(crate) coord: CellCoord,
    pub(crate) cell_id: CellId,
}

#[derive(Component)]
#[expect(dead_code)]
pub(crate) struct MapWorker {
    pub(crate) worker_id: WorkerId,
}

#[derive(Component)]
pub(crate) struct SelectionBorder;

#[derive(Resource, Default)]
pub(crate) struct MapEntities {
    cells: HashMap<CellCoord, Entity>,
    workers: HashMap<WorkerId, Entity>,
    overlays: Vec<Entity>,
    /// Up to 4 selection-border edge entities, spawned once and reused
    /// (transform-updated) instead of despawned/respawned every rebuild.
    selection: Vec<Entity>,
}

pub(crate) fn worker_display_coord(
    view: &LevelView,
    worker: &mining_engine::read::LevelViewWorker,
) -> Option<CellCoord> {
    worker.position.or_else(|| {
        worker
            .position_cell
            .and_then(|id| view.cells.iter().find(|c| c.id == id).map(|c| c.coord))
    })
}

pub(crate) fn worker_on_cell(view: &LevelView, coord: CellCoord) -> Option<WorkerId> {
    view.cells
        .iter()
        .find(|c| c.coord == coord)
        .and_then(|c| c.occupied_by_worker)
}

pub(crate) fn selected_worker_coord(view: &LevelView, worker_id: WorkerId) -> Option<CellCoord> {
    view.cells
        .iter()
        .find(|c| c.occupied_by_worker == Some(worker_id))
        .map(|c| c.coord)
        .or_else(|| {
            view.workers
                .iter()
                .find(|w| w.id == worker_id)
                .and_then(|w| worker_display_coord(view, w))
        })
}

pub(crate) fn placement_cell_at(
    view: &LevelView,
    coord: CellCoord,
) -> Option<&mining_engine::read::LevelViewCell> {
    view.cells.iter().find(|c| {
        c.coord == coord
            && c.visibility == CellVisibility::Scouted
            && matches!(c.kind, CellKind::Empty | CellKind::StairsArea)
    })
}

pub(crate) fn deposit_at_cell(
    view: &LevelView,
    coord: CellCoord,
) -> Option<&mining_engine::read::LevelViewCell> {
    view.cells.iter().find(|c| {
        c.coord == coord && c.kind == CellKind::Deposit && c.visibility == CellVisibility::Scouted
    })
}

fn drag_ghost_cell(
    input: &MapInputState,
    cursor: Option<Vec2>,
    camera: &MapCamera,
    window: &Window,
    tile: f32,
) -> Option<CellCoord> {
    input.dragging_worker?;
    let cursor = cursor?;
    Some(cursor_to_cell(cursor, camera, window, tile))
}

pub(crate) fn worker_level_color(level: u32) -> Color {
    match level {
        1 => Color::srgb(0.28, 0.58, 0.96),
        2 => Color::srgb(0.30, 0.78, 0.48),
        3 => Color::srgb(0.96, 0.82, 0.24),
        4 => Color::srgb(0.96, 0.52, 0.22),
        5 => Color::srgb(0.82, 0.38, 0.88),
        _ => Color::srgb(0.92, 0.32, 0.38),
    }
}

fn spawn_worker_sprite(
    commands: &mut Commands,
    worker_id: WorkerId,
    pos: CellCoord,
    tile: f32,
    sprite_size: f32,
    level: u32,
) -> Entity {
    let center = cell_world_pos(pos, tile);
    let color = worker_level_color(level);
    let body = sprite_size * 0.55;
    let font_px = (body * 0.62).clamp(10.0, 22.0);
    commands
        .spawn((
            Sprite {
                color,
                custom_size: Some(Vec2::splat(body)),
                ..default()
            },
            Transform::from_translation(center.with_z(1.0)),
            MapWorker { worker_id },
        ))
        .with_children(|parent| {
            parent.spawn((
                Text2d::new(level.to_string()),
                TextFont {
                    font_size: FontSize::Px(font_px),
                    ..default()
                },
                TextColor(Color::srgb(0.98, 0.98, 1.0)),
                Transform::from_translation(Vec3::Z * 0.15),
            ));
        })
        .id()
}

const SELECT_BORDER_COLOR: Color = Color::srgb(1.0, 0.88, 0.12);

fn selection_border_edges(coord: CellCoord, tile: f32) -> [(Vec2, Vec3); 4] {
    let center = cell_world_pos(coord, tile);
    let thickness = (tile * 0.14).clamp(2.5, 6.0);
    let span = tile - thickness;
    let half = tile * 0.5;
    [
        (
            Vec2::new(span, thickness),
            center + Vec3::new(0.0, half - thickness * 0.5, 0.35),
        ),
        (
            Vec2::new(span, thickness),
            center + Vec3::new(0.0, -half + thickness * 0.5, 0.35),
        ),
        (
            Vec2::new(thickness, span),
            center + Vec3::new(-half + thickness * 0.5, 0.0, 0.35),
        ),
        (
            Vec2::new(thickness, span),
            center + Vec3::new(half - thickness * 0.5, 0.0, 0.35),
        ),
    ]
}

/// Updates (or lazily spawns) the 4 selection-border edge sprites in place,
/// hiding them when there is nothing selected — avoids despawn/respawn churn.
fn update_selection_border(
    commands: &mut Commands,
    map: &mut MapEntities,
    coord: Option<CellCoord>,
    tile: f32,
    sprites: &mut Query<(&mut Transform, &mut Visibility), With<SelectionBorder>>,
) {
    let Some(coord) = coord else {
        for entity in &map.selection {
            if let Ok((_, mut vis)) = sprites.get_mut(*entity) {
                *vis = Visibility::Hidden;
            }
        }
        return;
    };

    let edges = selection_border_edges(coord, tile);

    if map.selection.is_empty() {
        for (size, pos) in edges {
            let entity = commands
                .spawn((
                    Sprite {
                        color: SELECT_BORDER_COLOR,
                        custom_size: Some(size),
                        ..default()
                    },
                    Transform::from_translation(pos),
                    SelectionBorder,
                ))
                .id();
            map.selection.push(entity);
        }
        return;
    }

    for (entity, (_size, pos)) in map.selection.iter().zip(edges) {
        if let Ok((mut transform, mut vis)) = sprites.get_mut(*entity) {
            transform.translation = pos;
            *vis = Visibility::Visible;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_level_view(
    mut commands: Commands,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Res<MapCamera>,
    cache: Res<LevelViewCache>,
    dirty: Res<EngineDirty>,
    mut map: ResMut<MapEntities>,
    input: Res<MapInputState>,
    mut selection_sprites: Query<(&mut Transform, &mut Visibility), With<SelectionBorder>>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let Some(view) = cache.view.as_ref() else {
        return;
    };

    let should_rebuild = dirty.0 || cache.viewport_changed || input.is_changed();
    if !should_rebuild {
        return;
    }

    let tile = cache.tile;
    let sprite_size = tile - 1.0;

    for entity in map.cells.drain().map(|(_, e)| e) {
        commands.entity(entity).despawn();
    }
    for entity in map.workers.drain().map(|(_, e)| e) {
        commands.entity(entity).despawn();
    }
    for entity in map.overlays.drain(..) {
        commands.entity(entity).despawn();
    }

    let cursor = window.cursor_position();
    let ghost_coord = drag_ghost_cell(&input, cursor, &camera, window, tile);

    let highlight_coord = ghost_coord.or_else(|| {
        input
            .selected_worker
            .and_then(|wid| selected_worker_coord(view, wid))
    });

    update_selection_border(
        &mut commands,
        &mut map,
        highlight_coord,
        tile,
        &mut selection_sprites,
    );

    let selected_target: Option<CellId> = input
        .selected_worker
        .and_then(|wid| view.workers.iter().find(|w| w.id == wid))
        .and_then(|w| w.target_cell);

    for cell in &view.cells {
        let resource_id = cell
            .components
            .iter()
            .find(|c| c.kind == ComponentKind::Resource)
            .and_then(|c| c.resource_id);
        let color = cell_fill_color(
            cell.id,
            cell.kind,
            cell.visibility,
            cell.accessibility,
            resource_id,
            selected_target,
        );
        let entity = commands
            .spawn((
                Sprite {
                    color,
                    custom_size: Some(Vec2::splat(sprite_size)),
                    ..default()
                },
                Transform::from_translation(cell_world_pos(cell.coord, tile)),
                MapCell {
                    coord: cell.coord,
                    cell_id: cell.id,
                },
            ))
            .id();
        map.cells.insert(cell.coord, entity);
    }

    for worker in &view.workers {
        if input.dragging_worker == Some(worker.id) {
            continue;
        }
        let pos = worker_display_coord(view, worker).unwrap_or(CellCoord::new(0, 0));
        let entity = spawn_worker_sprite(
            &mut commands,
            worker.id,
            pos,
            tile,
            sprite_size,
            worker.worker_level,
        );
        map.workers.insert(worker.id, entity);
    }

    if let (Some(worker_id), Some(ghost)) = (input.dragging_worker, ghost_coord) {
        let level = view
            .workers
            .iter()
            .find(|w| w.id == worker_id)
            .map(|w| w.worker_level)
            .unwrap_or(1);
        let entity = spawn_worker_sprite(&mut commands, worker_id, ghost, tile, sprite_size, level);
        map.overlays.push(entity);
    }
}

fn cell_color(
    kind: CellKind,
    visibility: CellVisibility,
    accessibility: CellAccessibility,
    resource_id: Option<ResourceId>,
) -> Color {
    if visibility == CellVisibility::Unknown {
        return Color::srgb(0.15, 0.15, 0.17);
    }
    let base = match kind {
        CellKind::Empty => Color::srgb(0.27, 0.27, 0.31),
        CellKind::Deposit => match resource_id {
            Some(rid) => {
                let [r, g, b] = resource_color(rid);
                Color::srgb(r, g, b)
            }
            None => Color::srgb(0.43, 0.31, 0.22),
        },
        CellKind::Obstacle => Color::srgb(0.18, 0.18, 0.20),
        CellKind::StairsArea => Color::srgb(0.78, 0.67, 0.24),
    };
    if accessibility == CellAccessibility::Reachable {
        brighten(base, 0.10)
    } else {
        base
    }
}

fn brighten(color: Color, amount: f32) -> Color {
    let [r, g, b, a] = color.to_srgba().to_f32_array();
    Color::srgba(
        (r + amount).min(1.0),
        (g + amount).min(1.0),
        (b + amount).min(1.0),
        a,
    )
}

/// Pure color of magenta indicating the target cell of the currently
/// selected worker.
const SELECTED_TARGET_COLOR: Color = Color::srgb(1.0, 0.0, 1.0);

/// Resolves the fill color for a single map cell: highlights it magenta when
/// it is the target cell of the currently selected worker, otherwise falls
/// back to the normal [`cell_color`] rules.
fn cell_fill_color(
    cell_id: CellId,
    kind: CellKind,
    visibility: CellVisibility,
    accessibility: CellAccessibility,
    resource_id: Option<ResourceId>,
    selected_target: Option<CellId>,
) -> Color {
    if selected_target == Some(cell_id) {
        return SELECTED_TARGET_COLOR;
    }
    cell_color(kind, visibility, accessibility, resource_id)
}

#[cfg(test)]
mod cell_fill_color_tests {
    use super::*;

    #[test]
    fn target_cell_is_magenta_when_selected() {
        let cell_id = CellId::new(1);
        let color = cell_fill_color(
            cell_id,
            CellKind::Deposit,
            CellVisibility::Scouted,
            CellAccessibility::Reachable,
            None,
            Some(cell_id),
        );
        assert_eq!(color, SELECTED_TARGET_COLOR);
    }

    #[test]
    fn non_target_cell_keeps_normal_color_when_selected() {
        let selected_id = CellId::new(1);
        let other_id = CellId::new(2);
        let color = cell_fill_color(
            other_id,
            CellKind::Deposit,
            CellVisibility::Scouted,
            CellAccessibility::Reachable,
            None,
            Some(selected_id),
        );
        assert_eq!(
            color,
            cell_color(
                CellKind::Deposit,
                CellVisibility::Scouted,
                CellAccessibility::Reachable,
                None,
            )
        );
    }

    #[test]
    fn cell_keeps_normal_color_when_nothing_selected() {
        let cell_id = CellId::new(1);
        let color = cell_fill_color(
            cell_id,
            CellKind::Empty,
            CellVisibility::Scouted,
            CellAccessibility::Reachable,
            None,
            None,
        );
        assert_eq!(
            color,
            cell_color(
                CellKind::Empty,
                CellVisibility::Scouted,
                CellAccessibility::Reachable,
                None,
            )
        );
    }

    #[test]
    fn deposit_with_gold_resource_uses_gold_color() {
        let gold = ResourceId::new(7);
        let color = cell_fill_color(
            CellId::new(1),
            CellKind::Deposit,
            CellVisibility::Scouted,
            CellAccessibility::Unreachable,
            Some(gold),
            None,
        );
        let [r, g, b] = resource_color(gold);
        assert_eq!(color, Color::srgb(r, g, b));
        // Отличается от породы без ресурса (коричневый).
        assert_ne!(
            color,
            cell_color(
                CellKind::Deposit,
                CellVisibility::Scouted,
                CellAccessibility::Unreachable,
                None,
            )
        );
        // Отличается от магенты target.
        assert_ne!(color, SELECTED_TARGET_COLOR);
    }

    #[test]
    fn deposit_with_gold_resource_target_stays_magenta() {
        let cell_id = CellId::new(1);
        let color = cell_fill_color(
            cell_id,
            CellKind::Deposit,
            CellVisibility::Scouted,
            CellAccessibility::Reachable,
            Some(ResourceId::new(7)),
            Some(cell_id),
        );
        assert_eq!(color, SELECTED_TARGET_COLOR);
    }
}
