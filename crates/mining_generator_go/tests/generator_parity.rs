//! Determinism and parity smoke tests for the Go-reference generator.

use mining_generator_go::{CHUNK_SIZE, GeneratedKind, new_level, validate};

#[test]
fn same_seed_same_map() {
    let a = new_level("l1", 1, "parity-seed", 1);
    let b = new_level("l1", 1, "parity-seed", 1);
    assert_eq!(a.entrance_cell, b.entrance_cell);
    assert_eq!(a.stairs_cell, b.stairs_cell);
    assert_eq!(a.cells.len(), b.cells.len());
    for (key, cell) in &a.cells {
        assert_eq!(b.cells.get(key), Some(cell));
    }
}

#[test]
fn initial_area_is_5x5_chunks() {
    let level = new_level("l1", 1, "area-seed", 1);
    assert_eq!(level.generated_chunks.len(), 25);
    assert!(validate(&level).has_path_from_entrance_to_exit);
}

#[test]
fn entrance_and_stairs_centers_in_chunk_grid() {
    let level = new_level("l1", 1, "centers", 1);
    let half = CHUNK_SIZE / 2;
    assert_eq!(level.entrance_cell, (half, half));
    let (sx, sy) = level.stairs_cell;
    assert_eq!(sx.rem_euclid(CHUNK_SIZE), half);
    assert_eq!(sy.rem_euclid(CHUNK_SIZE), half);
    assert_ne!(level.stairs_chunk, (0, 0));
}

#[test]
fn obstacle_ratio_near_twelve_percent() {
    let level = new_level("l1", 1, "obstacle-stats", 1);
    let total = level.cells.len();
    let obstacles = level
        .cells
        .values()
        .filter(|c| c.kind == GeneratedKind::Obstacle)
        .count();
    let ratio = obstacles as f64 / total as f64;
    assert!(
        (0.08..=0.16).contains(&ratio),
        "obstacle ratio {ratio} out of expected band"
    );
}
