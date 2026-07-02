//! T3.3 — генератор одного чанка по seed.
//!
//! Структурная генерация (комнаты + коридоры), а не независимая per-cell
//! случайность — иначе нельзя гарантировать «коридоры не шире 3».
//!
//! Паттерн чанка: база — все клетки `Obstacle` (стены, без компонентов);
//! поверх размещаем 1..=3 deposit-зоны (прямоугольники 3..=8) с ресурсами,
//! доступными на глубине уровня (`resources_at_depth`), взвешенно по
//! `base_rarity`; затем соединяем центры зон последовательно L-образными
//! коридорами ширины 1..=3. Остальное остаётся `Obstacle`.
//!
//! Гарантия пути start→stairs, стартовая область 3×3 и зона спуска 3×3
//! выполняются на уровне (T3.4) поверх сгенерированных чанков. Здесь —
//! локальный детерминированный паттерн одного чанка.

use mining_shared::{
    cell::{CellAccessibility, CellComponent, CellKind, CellVisibility, ComponentKind},
    ids::{CellId, LevelId, ResourceId},
    resources::{ResourceDef, resources_at_depth},
    types::ChunkCoord,
};

use crate::generation::chunk::{CHUNK_SIZE, Chunk, cell_coord};
use crate::generation::rng::{SeedRng, chunk_seed};
use crate::state::CellState;

/// Максимальная ширина коридора («коридоры не шире 3»).
pub const CORRIDOR_MAX_WIDTH: usize = 3;
/// Минимальный размер deposit-зоны.
pub const ZONE_MIN_SIZE: usize = 3;
/// Максимальный размер deposit-зоны (зоны могут быть шире коридоров).
pub const ZONE_MAX_SIZE: usize = 8;

/// Базовое количество породы на клетку (растёт с глубиной).
// ponytail: amounts условные, балансировка в BalanceConfig (T10.2).
fn rock_amount(depth: u32) -> u64 {
    100 + depth as u64 * 20
}

/// Базовое количество ресурса на клетку (растёт с глубиной).
// ponytail: amounts условные, балансировка в BalanceConfig (T10.2).
fn resource_amount(depth: u32) -> u64 {
    50 + depth as u64 * 10
}

/// Сгенерировать чанк по seed. Детерминированно: одинаковые входы → одинаковый
/// `Chunk` (включая компоненты и ratio).
///
/// `start_id` — базовый CellId для клеток чанка; id назначаются последовательно
/// `start_id.saturating_add(ly*32 + lx)`.
pub fn generate_chunk(
    seed_phrase: &str,
    level: LevelId,
    coord: ChunkCoord,
    generator_version: u32,
    start_id: CellId,
) -> Chunk {
    let depth = level.get();
    let mut rng = SeedRng::from_seed(chunk_seed(
        seed_phrase,
        depth,
        coord.0,
        coord.1,
        generator_version,
    ));

    // 1. База: все клетки Obstacle, без компонентов.
    let mut cells: [[CellState; CHUNK_SIZE]; CHUNK_SIZE] = std::array::from_fn(|ly| {
        std::array::from_fn(|lx| {
            let id = CellId::new(start_id.get().saturating_add((ly * CHUNK_SIZE + lx) as u32));
            CellState {
                id,
                level_id: level,
                coord: cell_coord(coord, lx, ly),
                kind: CellKind::Obstacle,
                visibility: CellVisibility::Unknown,
                accessibility: CellAccessibility::Unreachable,
                components: Vec::new(),
                occupied_by_worker: None,
                progress: 0,
                work_target: 0,
            }
        })
    });

    // 2. Размещаем 1..=3 deposit-зоны.
    let avail = resources_at_depth(depth);
    let zone_count = 1 + rng.next_range(3) as usize; // 1..=3
    let mut zone_centers: Vec<(usize, usize)> = Vec::with_capacity(zone_count);
    for _ in 0..zone_count {
        let span = (ZONE_MAX_SIZE - ZONE_MIN_SIZE + 1) as u32;
        let w = ZONE_MIN_SIZE + rng.next_range(span) as usize; // 3..=8
        let h = ZONE_MIN_SIZE + rng.next_range(span) as usize; // 3..=8
        let x0 = rng.next_range((CHUNK_SIZE - w + 1) as u32) as usize;
        let y0 = rng.next_range((CHUNK_SIZE - h + 1) as u32) as usize;
        let chosen = pick_zone_resources(&mut rng, avail);
        for row in &mut cells[y0..y0 + h] {
            for c in &mut row[x0..x0 + w] {
                c.kind = CellKind::Deposit;
                c.components = make_deposit_components(depth, &chosen);
            }
        }
        zone_centers.push((x0 + w / 2, y0 + h / 2));
    }

    // 3. Коридоры между центрами зон последовательно (L-образные, ширина 1..=3).
    for pair in zone_centers.windows(2) {
        let (x1, y1) = pair[0];
        let (x2, y2) = pair[1];
        let width = 1 + rng.next_range(CORRIDOR_MAX_WIDTH as u32) as usize; // 1..=3
        carve_corridor(&mut cells, x1, y1, x2, y2, width);
    }

    Chunk { coord, cells }
}

/// Выбрать 1..=min(3, avail.len()) различных ресурсов зоны, взвешенно по
/// `base_rarity`. Все клетки зоны получают одинаковый набор (когерентность).
fn pick_zone_resources(rng: &mut SeedRng, avail: &[ResourceDef]) -> Vec<ResourceId> {
    if avail.is_empty() {
        return Vec::new();
    }
    let max_res = avail.len().min(3);
    let nres = 1 + rng.next_range(max_res as u32) as usize; // 1..=max_res
    let mut chosen: Vec<ResourceId> = Vec::with_capacity(nres);
    let mut pool: Vec<&ResourceDef> = avail.iter().collect();
    for _ in 0..nres {
        let id = pick_weighted(rng, &pool);
        chosen.push(id);
        pool.retain(|r| r.id != id);
    }
    chosen
}

/// Взвешенный выбор ресурса по `base_rarity`.
// ponytail: modulo bias приемлем для генерации карты.
fn pick_weighted(rng: &mut SeedRng, items: &[&ResourceDef]) -> ResourceId {
    let total: u64 = items.iter().map(|r| r.base_rarity as u64).sum();
    assert!(total > 0, "pick_weighted: empty/zero-weight items");
    let mut pick = rng.next_u64() % total;
    for r in items {
        if pick < r.base_rarity as u64 {
            return r.id;
        }
        pick -= r.base_rarity as u64;
    }
    items.last().expect("non-empty items").id
}

/// Построить компоненты Deposit-клетки: 1 Rock (ratio 0.5) + по одному ресурсу
/// (сумма resource-ratio = 0.5, поровну). Сумма ratio всех компонентов ≈ 1.0.
/// Если ресурсов нет — только Rock с ratio 1.0.
pub(crate) fn make_deposit_components(depth: u32, chosen: &[ResourceId]) -> Vec<CellComponent> {
    let rock_amt = rock_amount(depth);
    let res_amt = resource_amount(depth);
    let nres = chosen.len();
    let res_ratio_each = if nres > 0 { 0.5_f32 / nres as f32 } else { 0.0 };
    let mut comps: Vec<CellComponent> = Vec::with_capacity(1 + nres);
    comps.push(CellComponent {
        kind: ComponentKind::Rock,
        resource_id: None,
        initial_amount: rock_amt,
        remaining_amount: rock_amt,
        ratio: if nres > 0 { 0.5 } else { 1.0 },
    });
    for &rid in chosen {
        comps.push(CellComponent {
            kind: ComponentKind::Resource,
            resource_id: Some(rid),
            initial_amount: res_amt,
            remaining_amount: res_amt,
            ratio: res_ratio_each,
        });
    }
    comps
}

/// Прорезать L-образный коридор ширины `width` (1..=3) между (x1,y1) и (x2,y2):
/// сначала горизонтальный сегмент по y1, затем вертикальный по x2. Клетки
/// коридора → `Empty` (без компонентов), перезаписывая Deposit.
fn carve_corridor(
    cells: &mut [[CellState; CHUNK_SIZE]; CHUNK_SIZE],
    x1: usize,
    y1: usize,
    x2: usize,
    y2: usize,
    width: usize,
) {
    // Горизонтальный сегмент: строки y1..y1+width, колонки x1..=x2.
    let y_end = (y1 + width).min(CHUNK_SIZE);
    let x_lo = x1.min(x2);
    let x_hi = x1.max(x2);
    for row in &mut cells[y1..y_end] {
        for c in &mut row[x_lo..=x_hi] {
            set_empty(c);
        }
    }
    // Вертикальный сегмент: колонки x2..x2+width, строки y1..=y2.
    let x_end = (x2 + width).min(CHUNK_SIZE);
    let y_lo = y1.min(y2);
    let y_hi = y1.max(y2);
    for row in &mut cells[y_lo..=y_hi] {
        for c in &mut row[x2..x_end] {
            set_empty(c);
        }
    }
}

/// Сделать клетку пустой (коридор): `Empty`, без компонентов.
fn set_empty(c: &mut CellState) {
    c.kind = CellKind::Empty;
    c.components = Vec::new();
}

#[cfg(test)]
// Тесты итерируют 32×32 сетку по индексам — читаемее, чем enumerate; 2D-доступ.
#[allow(clippy::needless_range_loop)]
mod tests {
    use super::*;
    use mining_shared::ids::ResourceId;
    use mining_shared::resources::RESOURCES;

    #[test]
    fn determinism() {
        let a = generate_chunk(
            "seed",
            LevelId::new(5),
            ChunkCoord::new(3, -2),
            1,
            CellId::new(100),
        );
        let b = generate_chunk(
            "seed",
            LevelId::new(5),
            ChunkCoord::new(3, -2),
            1,
            CellId::new(100),
        );
        // CellState не Eq (f32 ratio); сравниваем через Debug (детерминированный).
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        // Разный seed_phrase → разный паттерн.
        let c = generate_chunk(
            "other",
            LevelId::new(5),
            ChunkCoord::new(3, -2),
            1,
            CellId::new(100),
        );
        assert_ne!(format!("{a:?}"), format!("{c:?}"));
        // Разный generator_version / level → разный паттерн.
        let d = generate_chunk(
            "seed",
            LevelId::new(5),
            ChunkCoord::new(3, -2),
            2,
            CellId::new(100),
        );
        assert_ne!(format!("{a:?}"), format!("{d:?}"));
        let e = generate_chunk(
            "seed",
            LevelId::new(6),
            ChunkCoord::new(3, -2),
            1,
            CellId::new(100),
        );
        assert_ne!(format!("{a:?}"), format!("{e:?}"));
    }

    /// «Коридоры не шире 3»: нигде нет блока 4×4 полностью Empty-клеток
    /// (любой коридор/комната шириной ≥4 содержит такой блок).
    fn has_4x4_empty(c: &Chunk) -> bool {
        for ly in 0..CHUNK_SIZE - 3 {
            for lx in 0..CHUNK_SIZE - 3 {
                let mut all = true;
                for dy in 0..4 {
                    for dx in 0..4 {
                        if c.cell(lx + dx, ly + dy).kind != CellKind::Empty {
                            all = false;
                            break;
                        }
                    }
                    if !all {
                        break;
                    }
                }
                if all {
                    return true;
                }
            }
        }
        false
    }

    #[test]
    fn corridors_not_wider_than_3() {
        for level in [1u32, 3, 5, 8, 12] {
            for coord in [
                ChunkCoord::new(0, 0),
                ChunkCoord::new(1, -1),
                ChunkCoord::new(-2, 3),
                ChunkCoord::new(5, 5),
            ] {
                let c = generate_chunk("seed", LevelId::new(level), coord, 1, CellId::new(0));
                assert!(
                    !has_4x4_empty(&c),
                    "4x4 Empty block (corridor >3) at level {level}, coord {coord:?}"
                );
            }
        }
    }

    /// BFS по клеткам заданного kind (4-связность); возвращает bbox каждого
    /// связного компонента (w, h).
    fn components_bbox(c: &Chunk, kind: CellKind) -> Vec<(usize, usize)> {
        let mut visited = [[false; CHUNK_SIZE]; CHUNK_SIZE];
        let mut out = Vec::new();
        for ly0 in 0..CHUNK_SIZE {
            for lx0 in 0..CHUNK_SIZE {
                if visited[ly0][lx0] || c.cell(lx0, ly0).kind != kind {
                    continue;
                }
                let mut stack = vec![(lx0, ly0)];
                let (mut min_x, mut max_x) = (lx0, lx0);
                let (mut min_y, mut max_y) = (ly0, ly0);
                while let Some((lx, ly)) = stack.pop() {
                    if lx >= CHUNK_SIZE || ly >= CHUNK_SIZE || visited[ly][lx] {
                        continue;
                    }
                    if c.cell(lx, ly).kind != kind {
                        continue;
                    }
                    visited[ly][lx] = true;
                    min_x = min_x.min(lx);
                    max_x = max_x.max(lx);
                    min_y = min_y.min(ly);
                    max_y = max_y.max(ly);
                    stack.push((lx + 1, ly));
                    stack.push((lx.wrapping_sub(1), ly));
                    stack.push((lx, ly + 1));
                    stack.push((lx, ly.wrapping_sub(1)));
                }
                out.push((max_x - min_x + 1, max_y - min_y + 1));
            }
        }
        out
    }

    #[test]
    fn zones_can_be_wider() {
        // ≥40 чанков (level 5, разные coord): хотя бы один Deposit-компонент с
        // bbox_w≥4 или bbox_h≥4 — зоны могут быть шире коридоров (≤3).
        // Помечу: статистически определённая проверка (детерминированные seeds).
        let mut found_wide = false;
        for i in 0..40i32 {
            let c = generate_chunk(
                "seed",
                LevelId::new(5),
                ChunkCoord::new(i, -i),
                1,
                CellId::new(0),
            );
            for (w, h) in components_bbox(&c, CellKind::Deposit) {
                if w >= 4 || h >= 4 {
                    found_wide = true;
                    break;
                }
            }
            if found_wide {
                break;
            }
        }
        assert!(found_wide, "ни одной deposit-зоны шире 3 за 40 чанков");
    }

    #[test]
    fn deposit_components_well_formed() {
        let depth = 6u32;
        let c = generate_chunk(
            "seed",
            LevelId::new(depth),
            ChunkCoord::new(0, 0),
            1,
            CellId::new(0),
        );
        let avail: Vec<ResourceId> = resources_at_depth(depth).iter().map(|r| r.id).collect();
        for ly in 0..CHUNK_SIZE {
            for lx in 0..CHUNK_SIZE {
                let cell = c.cell(lx, ly);
                match cell.kind {
                    CellKind::Deposit => {
                        let rocks = cell
                            .components
                            .iter()
                            .filter(|x| x.kind == ComponentKind::Rock)
                            .count();
                        let res = cell
                            .components
                            .iter()
                            .filter(|x| x.kind == ComponentKind::Resource)
                            .count();
                        assert_eq!(rocks, 1, "Deposit at ({lx},{ly}): rocks={rocks}");
                        assert!(res >= 1, "Deposit at ({lx},{ly}): no resources");
                        let sum: f32 = cell.components.iter().map(|x| x.ratio).sum();
                        assert!(
                            (0.99..=1.01).contains(&sum),
                            "Deposit at ({lx},{ly}): ratio sum {sum}"
                        );
                        for comp in &cell.components {
                            if comp.kind == ComponentKind::Resource {
                                let rid = comp.resource_id.expect("resource id");
                                assert!(
                                    avail.contains(&rid),
                                    "Deposit at ({lx},{ly}): resource {rid:?} not at depth {depth}"
                                );
                                assert_eq!(comp.remaining_amount, comp.initial_amount);
                            }
                        }
                    }
                    CellKind::Empty | CellKind::Obstacle | CellKind::StairsArea => {
                        assert!(
                            cell.components.is_empty(),
                            "non-Deposit at ({lx},{ly}) has components"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn resources_scale_with_depth() {
        // level 1: только Stone.
        let c1 = generate_chunk(
            "seed",
            LevelId::new(1),
            ChunkCoord::new(0, 0),
            1,
            CellId::new(0),
        );
        for ly in 0..CHUNK_SIZE {
            for lx in 0..CHUNK_SIZE {
                let cell = c1.cell(lx, ly);
                for comp in &cell.components {
                    if comp.kind == ComponentKind::Resource {
                        assert_eq!(
                            comp.resource_id,
                            Some(ResourceId::new(1)),
                            "level 1 должен содержать только Stone"
                        );
                    }
                }
            }
        }
        // level 12: ресурсы валидны (из полной таблицы).
        let c12 = generate_chunk(
            "seed",
            LevelId::new(12),
            ChunkCoord::new(0, 0),
            1,
            CellId::new(0),
        );
        let all: Vec<ResourceId> = RESOURCES.iter().map(|r| r.id).collect();
        for ly in 0..CHUNK_SIZE {
            for lx in 0..CHUNK_SIZE {
                for comp in &c12.cell(lx, ly).components {
                    if comp.kind == ComponentKind::Resource {
                        let rid = comp.resource_id.unwrap();
                        assert!(all.contains(&rid), "unknown resource {rid:?} at level 12");
                    }
                }
            }
        }
    }
}
