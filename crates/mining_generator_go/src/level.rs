//! Level construction — port of `lua/generation/level.lua`.

use std::collections::{HashMap, HashSet};

use crate::chunks::{Bounds, generate_initial_area};
use crate::validation::validate;

#[derive(Clone, Debug)]
pub struct GeneratedLevel {
    pub id: String,
    pub depth: u32,
    pub seed_phrase: String,
    pub generator_version: u32,
    pub cells: HashMap<(i32, i32), crate::cells::GeneratedCell>,
    pub generated_chunks: HashSet<(i32, i32)>,
    pub bounds: Option<Bounds>,
    pub entrance_cell: (i32, i32),
    pub stairs_cell: (i32, i32),
    pub stairs_chunk: (i32, i32),
}

pub fn new_level(
    id: &str,
    depth: u32,
    seed_phrase: &str,
    generator_version: u32,
) -> GeneratedLevel {
    let mut level = GeneratedLevel {
        id: id.to_string(),
        depth,
        seed_phrase: seed_phrase.to_string(),
        generator_version,
        cells: HashMap::new(),
        generated_chunks: HashSet::new(),
        bounds: None,
        entrance_cell: (0, 0),
        stairs_cell: (0, 0),
        stairs_chunk: (0, 0),
    };
    generate_initial_area(&mut level);
    let validation = validate(&level);
    assert!(
        validation.has_path_from_entrance_to_exit,
        "generator invariant violated: no path from entrance to stairs"
    );
    level
}
