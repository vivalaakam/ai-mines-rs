//! Faithful Rust port of `ai-mines-go/lua/generation/*`.
//!
//! Park-Miller RNG, 5×5 initial chunk area, obstacle/deposit fill, biased path
//! carving, lazy chunk corridors — same algorithms as the Go+Lua reference.

mod cells;
mod chunks;
mod level;
mod resources;
mod rng;
mod validation;

pub use cells::{GeneratedCell, GeneratedComponent, GeneratedKind};
pub use chunks::{
    AREA_RADIUS, Bounds, CHUNK_SIZE, OBSTACLE_CHANCE, carve_path, ensure_chunk, fill_chunk,
    generate_initial_area, validate_path_exists,
};
pub use level::{GeneratedLevel, new_level};
pub use resources::{GenerationResource, resource_id_for_slug};
pub use rng::{GoRng, hash_seed};
pub use validation::validate;
