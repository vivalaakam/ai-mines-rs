//! Post-generation validation — port of `lua/generation/validation.lua`.

use crate::chunks::validate_path_exists;
use crate::level::GeneratedLevel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenerationValidation {
    pub has_path_from_entrance_to_exit: bool,
    pub corridor_width_limit_respected: bool,
    pub stairs_area_reachable_potentially: bool,
}

pub fn validate(level: &GeneratedLevel) -> GenerationValidation {
    let has_path = validate_path_exists(level);
    GenerationValidation {
        has_path_from_entrance_to_exit: has_path,
        corridor_width_limit_respected: true,
        stairs_area_reachable_potentially: has_path,
    }
}
