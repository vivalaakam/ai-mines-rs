//! Cell factory — port of `lua/generation/cells.lua`.

use crate::resources::pick_resource;
use crate::rng::GoRng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeneratedKind {
    Empty,
    Obstacle,
    Deposit,
    StairsArea,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedComponent {
    pub is_rock: bool,
    pub resource_slug: Option<&'static str>,
    pub ratio: f64,
    pub initial_amount: f64,
    pub remaining_amount: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedCell {
    pub x: i32,
    pub y: i32,
    pub kind: GeneratedKind,
    pub components: Vec<GeneratedComponent>,
}

pub fn new_obstacle(x: i32, y: i32) -> GeneratedCell {
    GeneratedCell {
        x,
        y,
        kind: GeneratedKind::Obstacle,
        components: Vec::new(),
    }
}

pub fn new_deposit(x: i32, y: i32, depth: u32, rng: &mut GoRng) -> GeneratedCell {
    let total_units = 100.0;
    let rock_ratio = 0.5 + rng.next() * 0.2;
    let remaining_ratio = 1.0 - rock_ratio;

    let resource_slug = pick_resource(rng, depth);
    let mut components = vec![GeneratedComponent {
        is_rock: true,
        resource_slug: None,
        ratio: rock_ratio,
        initial_amount: total_units * rock_ratio,
        remaining_amount: total_units * rock_ratio,
    }];

    if let Some(slug) = resource_slug {
        components.push(GeneratedComponent {
            is_rock: false,
            resource_slug: Some(slug),
            ratio: remaining_ratio,
            initial_amount: total_units * remaining_ratio,
            remaining_amount: total_units * remaining_ratio,
        });
    } else {
        components[0].ratio = 1.0;
        components[0].initial_amount = total_units;
        components[0].remaining_amount = total_units;
    }

    GeneratedCell {
        x,
        y,
        kind: GeneratedKind::Deposit,
        components,
    }
}

pub fn set_kind_empty(cell: &mut GeneratedCell, kind: GeneratedKind) {
    cell.kind = kind;
    cell.components.clear();
}
