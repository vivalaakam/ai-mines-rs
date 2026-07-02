//! Chunk fill, path carving, lazy generation — port of `lua/generation/chunks.lua`.

use std::collections::HashSet;

use crate::cells::{GeneratedKind, new_deposit, new_obstacle, set_kind_empty};
use crate::level::GeneratedLevel;
use crate::rng::{GoRng, MixValue, hash_seed};

pub const CHUNK_SIZE: i32 = 32;
pub const AREA_RADIUS: i32 = 2;
pub const OBSTACLE_CHANCE: f64 = 0.12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

fn cell_key(x: i32, y: i32) -> (i32, i32) {
    (x, y)
}

fn chunk_key(cx: i32, cy: i32) -> (i32, i32) {
    (cx, cy)
}

fn chunk_seed(seed_phrase: &str, depth: u32, generator_version: u32, cx: i32, cy: i32) -> i64 {
    hash_seed(&[
        MixValue::Str(seed_phrase),
        MixValue::Int(i64::from(depth)),
        MixValue::Int(i64::from(generator_version)),
        MixValue::Int(i64::from(cx)),
        MixValue::Int(i64::from(cy)),
    ])
}

/// Fills obstacle/deposit content for one chunk (no path carving).
pub fn fill_chunk(level: &mut GeneratedLevel, cx: i32, cy: i32) {
    let mut rng = GoRng::new(chunk_seed(
        &level.seed_phrase,
        level.depth,
        level.generator_version,
        cx,
        cy,
    ));
    let ox = cx * CHUNK_SIZE;
    let oy = cy * CHUNK_SIZE;
    for lx in 0..CHUNK_SIZE {
        for ly in 0..CHUNK_SIZE {
            let x = ox + lx;
            let y = oy + ly;
            let key = cell_key(x, y);
            if level.cells.contains_key(&key) {
                continue;
            }
            let cell = if rng.next() < OBSTACLE_CHANCE {
                new_obstacle(x, y)
            } else {
                new_deposit(x, y, level.depth, &mut rng)
            };
            level.cells.insert(key, cell);
        }
    }
    level.generated_chunks.insert(chunk_key(cx, cy));

    let min_x = ox;
    let min_y = oy;
    let max_x = ox + CHUNK_SIZE - 1;
    let max_y = oy + CHUNK_SIZE - 1;
    level.bounds = Some(match level.bounds {
        Some(b) => Bounds {
            min_x: b.min_x.min(min_x),
            min_y: b.min_y.min(min_y),
            max_x: b.max_x.max(max_x),
            max_y: b.max_y.max(max_y),
        },
        None => Bounds {
            min_x,
            min_y,
            max_x,
            max_y,
        },
    });
}

fn carve_area(
    level: &mut GeneratedLevel,
    center_x: i32,
    center_y: i32,
    size: i32,
    kind: GeneratedKind,
) {
    let half = size / 2;
    for x in (center_x - half)..=(center_x + half) {
        for y in (center_y - half)..=(center_y + half) {
            let key = cell_key(x, y);
            if let Some(cell) = level.cells.get_mut(&key) {
                set_kind_empty(cell, kind);
            }
        }
    }
}

fn ensure_diggable(level: &mut GeneratedLevel, rng: &mut GoRng, x: i32, y: i32) {
    let key = cell_key(x, y);
    let Some(cell) = level.cells.get(&key) else {
        return;
    };
    if cell.kind == GeneratedKind::Obstacle {
        level.cells.insert(key, new_deposit(x, y, level.depth, rng));
    }
}

/// Biased random walk path; marks visited cells diggable (deposit).
pub fn carve_path(level: &mut GeneratedLevel, rng: &mut GoRng, x1: i32, y1: i32, x2: i32, y2: i32) {
    let mut x = x1;
    let mut y = y1;
    let mut guard = 0;
    let max_steps = (x2 - x1).abs() + (y2 - y1).abs();
    let max_steps = max_steps * 6 + 50;
    while (x != x2 || y != y2) && guard < max_steps {
        guard += 1;
        ensure_diggable(level, rng, x, y);

        let mut dx = 0;
        let mut dy = 0;
        if rng.next() < 0.75 {
            if x != x2 && (y == y2 || rng.next() < 0.5) {
                dx = if x < x2 { 1 } else { -1 };
            } else {
                dy = if y < y2 { 1 } else { -1 };
            }
        } else {
            match rng.next_int(1, 4) {
                1 => dx = 1,
                2 => dx = -1,
                3 => dy = 1,
                _ => dy = -1,
            }
        }
        x += dx;
        y += dy;
    }
    ensure_diggable(level, rng, x2, y2);
}

/// Eager 5×5 starting area + entrance + path + stairs.
pub fn generate_initial_area(level: &mut GeneratedLevel) {
    let half = AREA_RADIUS;
    for cx in -half..=half {
        for cy in -half..=half {
            fill_chunk(level, cx, cy);
        }
    }

    let mut rng = GoRng::new(hash_seed(&[
        MixValue::Str(&level.seed_phrase),
        MixValue::Int(i64::from(level.depth)),
        MixValue::Int(i64::from(level.generator_version)),
        MixValue::Str("stairs-pick"),
        MixValue::Int(0),
    ]));

    let mut candidates = Vec::new();
    for cx in -half..=half {
        for cy in -half..=half {
            if cx != 0 || cy != 0 {
                candidates.push((cx, cy));
            }
        }
    }
    let pick = rng.next_int(1, candidates.len() as i32) - 1;
    let stairs_chunk = candidates[pick as usize];

    let half32 = CHUNK_SIZE / 2;
    let entrance_center = (half32, half32);
    let stairs_center = (
        stairs_chunk.0 * CHUNK_SIZE + half32,
        stairs_chunk.1 * CHUNK_SIZE + half32,
    );

    carve_area(
        level,
        entrance_center.0,
        entrance_center.1,
        3,
        GeneratedKind::Empty,
    );
    carve_path(
        level,
        &mut rng,
        entrance_center.0,
        entrance_center.1,
        stairs_center.0,
        stairs_center.1,
    );
    carve_area(
        level,
        stairs_center.0,
        stairs_center.1,
        3,
        GeneratedKind::StairsArea,
    );

    level.entrance_cell = entrance_center;
    level.stairs_cell = stairs_center;
    level.stairs_chunk = stairs_chunk;
}

/// Lazy chunk outside initial area with west→east corridor.
pub fn ensure_chunk(level: &mut GeneratedLevel, cx: i32, cy: i32) {
    if level.generated_chunks.contains(&chunk_key(cx, cy)) {
        return;
    }
    fill_chunk(level, cx, cy);
    let mut rng = GoRng::new(hash_seed(&[
        MixValue::Str(&level.seed_phrase),
        MixValue::Int(i64::from(level.depth)),
        MixValue::Int(i64::from(level.generator_version)),
        MixValue::Str("corridor"),
        MixValue::Int(i64::from(cx) * 100_000 + i64::from(cy)),
    ]));
    let ox = cx * CHUNK_SIZE;
    let oy = cy * CHUNK_SIZE;
    let mid_y = oy + rng.next_int(4, CHUNK_SIZE - 5);
    let end_y = mid_y + rng.next_int(-3, 3);
    carve_path(level, &mut rng, ox, mid_y, ox + CHUNK_SIZE - 1, end_y);
}

pub fn validate_path_exists(level: &GeneratedLevel) -> bool {
    let start = level.entrance_cell;
    let goal = level.stairs_cell;
    let mut visited: HashSet<(i32, i32)> = HashSet::new();
    let mut queue = vec![start];
    visited.insert(start);
    let mut head = 0usize;
    while head < queue.len() {
        let node = queue[head];
        head += 1;
        if node == goal {
            return true;
        }
        for (nx, ny) in [
            (node.0 + 1, node.1),
            (node.0 - 1, node.1),
            (node.0, node.1 + 1),
            (node.0, node.1 - 1),
        ] {
            let key = cell_key(nx, ny);
            if visited.contains(&key) {
                continue;
            }
            if let Some(cell) = level.cells.get(&key)
                && cell.kind != GeneratedKind::Obstacle
            {
                visited.insert(key);
                queue.push(key);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::new_level;

    #[test]
    fn initial_area_has_path() {
        let level = new_level("l1", 1, "seed-path", 1);
        assert!(validate_path_exists(&level));
    }

    #[test]
    fn entrance_is_open_3x3() {
        let level = new_level("l1", 1, "seed-entrance", 1);
        let (ex, ey) = level.entrance_cell;
        for x in (ex - 1)..=(ex + 1) {
            for y in (ey - 1)..=(ey + 1) {
                let cell = level.cells.get(&(x, y)).expect("entrance cell");
                assert_eq!(cell.kind, GeneratedKind::Empty);
            }
        }
    }
}
