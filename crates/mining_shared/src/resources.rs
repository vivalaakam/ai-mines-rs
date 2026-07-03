//! T1.3 — Ресурсы: определения.
//!
//! Таблица 12 ресурсов (docs/game-design.md:38-51). `base_rarity` —
//! относительный целочисленный вес в пуле генерации (больше = чаще).
//! Вероятность появления на уровне: `p = base_rarity * depth_factor(levelDepth)`
//! (docs/game-design.md:53-56); форма `depth_factor` — `BalanceConfig`
//! (T10.2), здесь не реализуется.

use crate::ids::ResourceId;

/// Определение ресурса (T1.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResourceDef {
    pub id: ResourceId,
    pub name: &'static str,
    /// Относительный вес в пуле генерации (больше = чаще).
    pub base_rarity: u32,
    /// Минимальная глубина появления (1..=12). Ресурс не появляется выше.
    pub min_depth: u32,
}

/// Каноническая таблица 12 ресурсов (docs/game-design.md:38-51).
/// Упорядочена по `min_depth` 1..=12 — по одному новому ресурсу на уровень
/// (REQUIREMENTS.md:65).
pub const RESOURCES: [ResourceDef; 12] = [
    ResourceDef {
        id: ResourceId::new(1),
        name: "Stone",
        base_rarity: 1000,
        min_depth: 1,
    },
    ResourceDef {
        id: ResourceId::new(2),
        name: "Copper",
        base_rarity: 600,
        min_depth: 2,
    },
    ResourceDef {
        id: ResourceId::new(3),
        name: "Tin",
        base_rarity: 450,
        min_depth: 3,
    },
    ResourceDef {
        id: ResourceId::new(4),
        name: "Iron",
        base_rarity: 350,
        min_depth: 4,
    },
    ResourceDef {
        id: ResourceId::new(5),
        name: "Coal",
        base_rarity: 280,
        min_depth: 5,
    },
    ResourceDef {
        id: ResourceId::new(6),
        name: "Silver",
        base_rarity: 200,
        min_depth: 6,
    },
    ResourceDef {
        id: ResourceId::new(7),
        name: "Gold",
        base_rarity: 140,
        min_depth: 7,
    },
    ResourceDef {
        id: ResourceId::new(8),
        name: "Platinum",
        base_rarity: 90,
        min_depth: 8,
    },
    ResourceDef {
        id: ResourceId::new(9),
        name: "Titanium",
        base_rarity: 60,
        min_depth: 9,
    },
    ResourceDef {
        id: ResourceId::new(10),
        name: "Uranium",
        base_rarity: 38,
        min_depth: 10,
    },
    ResourceDef {
        id: ResourceId::new(11),
        name: "Diamond",
        base_rarity: 22,
        min_depth: 11,
    },
    ResourceDef {
        id: ResourceId::new(12),
        name: "Mithril",
        base_rarity: 12,
        min_depth: 12,
    },
];

/// Все 12 ресурсов (канонический порядок).
#[inline]
pub fn all_resources() -> &'static [ResourceDef] {
    &RESOURCES
}

/// Поиск по id.
pub fn resource_by_id(id: ResourceId) -> Option<&'static ResourceDef> {
    RESOURCES.iter().find(|r| r.id == id)
}

/// Поиск по имени (case-sensitive, каноническое имя).
pub fn resource_by_name(name: &str) -> Option<&'static ResourceDef> {
    RESOURCES.iter().find(|r| r.name == name)
}

/// sRGB-палитра ресурсов (канонический порядок id 1..=12): по одному цвету
/// на ресурс для цветового дифференцирования Deposit-клеток на карте.
pub const RESOURCE_COLORS: [[f32; 3]; 12] = [
    [0.62, 0.58, 0.50], // 1  Stone    тёплый бежевый (песчаник)
    [0.78, 0.45, 0.22], // 2  Copper   медно-оранжевый
    [0.72, 0.78, 0.82], // 3  Tin      бледно-голубовато-серый
    [0.55, 0.32, 0.22], // 4  Iron     ржаво-коричневый
    [0.10, 0.10, 0.14], // 5  Coal     почти чёрный
    [0.88, 0.90, 0.93], // 6  Silver   светлый серебристо-белый
    [0.92, 0.78, 0.18], // 7  Gold     золото
    [0.92, 0.90, 0.88], // 8  Platinum бело-розоватый
    [0.40, 0.45, 0.55], // 9  Titanium тёмно-стальной с синевой
    [0.40, 0.82, 0.28], // 10 Uranium  зелёный
    [0.45, 0.88, 0.98], // 11 Diamond  голубой
    [0.58, 0.40, 0.90], // 12 Mithril  фиолетовый
];

/// Возвращает sRGB-цвет ресурса по его id. Индекс ресурса в `RESOURCES`
/// совпадает с `id.get()-1` (см. тест `ids_match_index_plus_one`).
/// На невалидном id возвращает fallback-серый, не паникуя.
pub fn resource_color(id: ResourceId) -> [f32; 3] {
    let idx = id.get() as usize;
    if idx >= 1 && idx <= 12 {
        RESOURCE_COLORS[idx - 1]
    } else {
        [1.0, 0.0, 0.5]
    }
}

/// Ресурсы, доступные на уровне `depth` (`min_depth <= depth`).
/// Таблица упорядочена по `min_depth`, поэтому результат — префикс массива.
pub fn resources_at_depth(depth: u32) -> &'static [ResourceDef] {
    let end = RESOURCES
        .iter()
        .position(|r| r.min_depth > depth)
        .unwrap_or(RESOURCES.len());
    &RESOURCES[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_monotonic_by_min_depth() {
        for w in RESOURCES.windows(2) {
            assert_eq!(w[0].min_depth + 1, w[1].min_depth, "non-monotonic");
        }
        assert_eq!(RESOURCES[0].min_depth, 1);
        assert_eq!(RESOURCES[11].min_depth, 12);
    }

    #[test]
    fn ids_match_index_plus_one() {
        for (i, r) in RESOURCES.iter().enumerate() {
            assert_eq!(r.id.get(), (i + 1) as u32);
        }
    }

    #[test]
    fn resources_at_depth_one_new_per_level() {
        for d in 1..=12u32 {
            assert_eq!(resources_at_depth(d).len(), d as usize, "depth={d}");
        }
        assert_eq!(resources_at_depth(0).len(), 0);
        assert_eq!(resources_at_depth(13).len(), 12);
    }

    #[test]
    fn lookup() {
        assert_eq!(resource_by_id(ResourceId::new(7)).unwrap().name, "Gold");
        assert_eq!(resource_by_name("Diamond").unwrap().id.get(), 11);
        assert!(resource_by_id(ResourceId::new(99)).is_none());
        assert!(resource_by_name("Wood").is_none());
    }

    #[test]
    fn resource_color_matches_index() {
        // id соответствует индексу id-1 в RESOURCE_COLORS.
        for (i, r) in RESOURCES.iter().enumerate() {
            assert_eq!(resource_color(r.id), RESOURCE_COLORS[i]);
        }
    }

    #[test]
    fn resource_color_stone_gold_diamond_differ() {
        let stone = resource_color(ResourceId::new(1));
        let gold = resource_color(ResourceId::new(7));
        let diamond = resource_color(ResourceId::new(11));
        assert_ne!(stone, gold);
        assert_ne!(gold, diamond);
        assert_ne!(stone, diamond);
    }

    #[test]
    fn resource_color_all_unique() {
        for i in 1..=12u32 {
            for j in (i + 1)..=12u32 {
                assert_ne!(
                    resource_color(ResourceId::new(i)),
                    resource_color(ResourceId::new(j)),
                    "colors collide for ids {i} and {j}"
                );
            }
        }
    }

    #[test]
    fn resource_color_invalid_id_fallback() {
        assert_eq!(resource_color(ResourceId::new(0)), [1.0, 0.0, 0.5]);
        assert_eq!(resource_color(ResourceId::new(13)), [1.0, 0.0, 0.5]);
    }

    #[test]
    fn coal_distinct_from_unknown_and_obstacle() {
        let coal = resource_color(ResourceId::new(5));
        let unknown = [0.15, 0.15, 0.17];
        let obstacle = [0.18, 0.18, 0.20];
        // Хотя бы один канал отличается >= 0.03 от каждого системного цвета.
        let du = coal.iter().zip(unknown.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        let dob = coal.iter().zip(obstacle.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(du >= 0.03, "coal too close to Unknown: coal={coal:?} unknown={unknown:?} maxdiff={du}");
        assert!(dob >= 0.03, "coal too close to Obstacle: coal={coal:?} obstacle={obstacle:?} maxdiff={dob}");
    }

    #[test]
    fn stone_distinct_from_coal() {
        // Камень и уголь — оба «серые» по природе, должны различаться
        // заметно (по hue/яркости), а не сливаться. Порог 0.30 поканально.
        let stone = resource_color(ResourceId::new(1));
        let coal = resource_color(ResourceId::new(5));
        let d = stone
            .iter()
            .zip(coal.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(d >= 0.30, "stone too close to coal: stone={stone:?} coal={coal:?} maxdiff={d}");
    }
}
