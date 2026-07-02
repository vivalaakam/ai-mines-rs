//! Resource weights — port of `lua/config/resources.lua` + `generation/resources.lua`.

use mining_shared::ids::ResourceId;

use crate::rng::GoRng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepthWeight {
    pub from_depth: u32,
    pub weight: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct GenerationResource {
    pub slug: &'static str,
    pub unlock_depth: u32,
    pub weights: &'static [DepthWeight],
}

/// Same table/order as `lua/config/resources.lua`.
pub const GENERATION_RESOURCES: [GenerationResource; 12] = [
    GenerationResource {
        slug: "stone",
        unlock_depth: 1,
        weights: &[DepthWeight {
            from_depth: 1,
            weight: 60,
        }],
    },
    GenerationResource {
        slug: "coal",
        unlock_depth: 1,
        weights: &[DepthWeight {
            from_depth: 1,
            weight: 30,
        }],
    },
    GenerationResource {
        slug: "copper",
        unlock_depth: 2,
        weights: &[
            DepthWeight {
                from_depth: 1,
                weight: 0,
            },
            DepthWeight {
                from_depth: 2,
                weight: 25,
            },
        ],
    },
    GenerationResource {
        slug: "tin",
        unlock_depth: 2,
        weights: &[DepthWeight {
            from_depth: 2,
            weight: 20,
        }],
    },
    GenerationResource {
        slug: "iron",
        unlock_depth: 3,
        weights: &[DepthWeight {
            from_depth: 3,
            weight: 25,
        }],
    },
    GenerationResource {
        slug: "zinc",
        unlock_depth: 3,
        weights: &[DepthWeight {
            from_depth: 3,
            weight: 15,
        }],
    },
    GenerationResource {
        slug: "silver",
        unlock_depth: 4,
        weights: &[DepthWeight {
            from_depth: 4,
            weight: 15,
        }],
    },
    GenerationResource {
        slug: "quartz",
        unlock_depth: 4,
        weights: &[DepthWeight {
            from_depth: 4,
            weight: 18,
        }],
    },
    GenerationResource {
        slug: "gold",
        unlock_depth: 5,
        weights: &[DepthWeight {
            from_depth: 5,
            weight: 10,
        }],
    },
    GenerationResource {
        slug: "platinum",
        unlock_depth: 6,
        weights: &[DepthWeight {
            from_depth: 6,
            weight: 6,
        }],
    },
    GenerationResource {
        slug: "diamond",
        unlock_depth: 7,
        weights: &[DepthWeight {
            from_depth: 7,
            weight: 4,
        }],
    },
    GenerationResource {
        slug: "mithril",
        unlock_depth: 8,
        weights: &[DepthWeight {
            from_depth: 8,
            weight: 2,
        }],
    },
];

fn weight_at_depth(resource: &GenerationResource, depth: u32) -> u32 {
    let mut weight = 0;
    for entry in resource.weights {
        if depth >= entry.from_depth {
            weight = entry.weight;
        }
    }
    weight
}

pub fn pick_resource(rng: &mut GoRng, depth: u32) -> Option<&'static str> {
    let mut available: Vec<(&GenerationResource, u32)> = Vec::new();
    for r in &GENERATION_RESOURCES {
        let w = weight_at_depth(r, depth);
        if w > 0 {
            available.push((r, w));
        }
    }
    if available.is_empty() {
        return None;
    }
    let weights: Vec<u32> = available.iter().map(|(_, w)| *w).collect();
    let idx = rng.weighted_index(&weights)? - 1;
    Some(available[idx].0.slug)
}

/// Maps Go resource slugs to `mining_shared` ids (by semantic name).
pub fn resource_id_for_slug(slug: &str) -> Option<ResourceId> {
    let id = match slug {
        "stone" => 1,
        "coal" => 5,
        "copper" => 2,
        "tin" => 3,
        "iron" => 4,
        "zinc" => 3,
        "silver" => 6,
        "quartz" => 2,
        "gold" => 7,
        "platinum" => 8,
        "diamond" => 11,
        "mithril" => 12,
        _ => return None,
    };
    Some(ResourceId::new(id))
}
