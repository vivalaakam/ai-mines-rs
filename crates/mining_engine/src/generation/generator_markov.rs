//! Марковский генератор залежей (детерминированный, через границы чанков).
//!
//! Алгоритм: грубая сетка seed-точек залежей (шаг `GRID_STEP`) → per-cell
//! заливка по чебышевскому расстоянию до ближайших seed'ов с убывающей
//! вероятностью заполнения. Кластеры переменного размера (R до `RMAX`),
//! покрывают несколько чанков, детерминированно и order-independent
//! (`cell_seed` от глобальных координат, не от чанка).
//!
//! Коридоры/entrance/stairs прорезаются поверх залежей: entrance 3×3 — Empty,
//! stairs 3×3 — StairsArea, соединяющий коридор — mineable Deposit (как go
//! `ensure_diggable`), чтобы stairs не была достижима до разработки.
//! Аналог go `chunks.rs` под `SeedRng`/`CellState`.

use mining_shared::{
    cell::{CellAccessibility, CellKind, CellVisibility},
    ids::{CellId, LevelId, ResourceId},
    resources::resources_at_depth,
    types::{CellCoord, ChunkCoord},
};

use crate::generation::chunk::{CHUNK_SIZE, Chunk, cell_coord, chunk_of, local_of};
use crate::generation::generator::make_deposit_components;
use crate::generation::rng::{SeedRng, hash_seed};
use crate::state::{CellState, EngineState, NewGameConfig};

/// Шаг грубой сетки seed-точек (каждая `GRID_STEP × GRID_STEP` клеток).
// ponytail: настроечное значение, калибровка позже.
pub const GRID_STEP: i32 = 8;
/// Вероятность наличия seed-точки в ячейке грубой сетки.
// ponytail: настроечное значение, калибровка позже.
pub const P_SEED: f32 = 0.20;
/// Вероятность того, что ресурс seed'а — уголь (иначе железо).
// ponytail: настроечное значение, калибровка позже.
pub const P_COAL: f32 = 0.6;
/// Максимальный радиус кластера залежи (чебышевский), R ∈ 0..=RMAX.
// ponytail: настроечное значение, калибровка позже.
pub const RMAX: u32 = 6;
/// Базовая вероятность заполнения клетки (убывает к краю кластера).
// ponytail: настроечное значение, калибровка позже.
pub const P_FILL: f32 = 0.9;

/// Радиус стартовой области (5×5 чанков вокруг (0,0)).
pub const AREA_RADIUS: i32 = 2;

/// Радиус зоны entrance/stairs (3×3).
pub const START_AREA: i32 = 3;

/// Версия генератора, включающая марковскую модель залежей.
pub const MARKOV_GEN_VERSION: u32 = 2;

/// ResourceId угля (см. `resources::RESOURCES`).
const COAL: ResourceId = ResourceId::new(5);
/// ResourceId железа.
const IRON: ResourceId = ResourceId::new(4);

/// Детерминированный seed для глобальной координаты клетки (FNV-1a по
/// аналогии с `hash_seed`). Order-independent: зависит только от
/// `seed_phrase`, глубины, версии генератора и глобальных `(gx, gy)`.
fn cell_seed(seed_phrase: &str, depth: u32, gen_version: u32, gx: i32, gy: i32) -> u64 {
    hash_seed(
        seed_phrase,
        &[
            &depth.to_string(),
            &gen_version.to_string(),
            &gx.to_string(),
            &gy.to_string(),
        ],
    )
}

/// Детерминированный seed для ячейки грубой сетки (bx, by).
fn coarse_seed(seed_phrase: &str, depth: u32, gen_version: u32, bx: i32, by: i32) -> u64 {
    hash_seed(
        seed_phrase,
        &[
            &depth.to_string(),
            &gen_version.to_string(),
            "coarse",
            &bx.to_string(),
            &by.to_string(),
        ],
    )
}

/// Описание seed-точки залежи.
struct Seed {
    sx: i32,
    sy: i32,
    r: i32,
    resource: ResourceId,
}

/// Вычислить seed-точку для ячейки грубой сетки (bx, by), если она есть.
fn coarse_seed_point(
    seed_phrase: &str,
    depth: u32,
    gen_version: u32,
    bx: i32,
    by: i32,
) -> Option<Seed> {
    let mut rng = SeedRng::from_seed(coarse_seed(seed_phrase, depth, gen_version, bx, by));
    if rng.next_f32() >= P_SEED {
        return None;
    }
    let resource = if rng.next_f32() < P_COAL { COAL } else { IRON };
    let r = rng.next_range(RMAX + 1) as i32;
    // База/центр ячейки грубой сетки.
    let sx = bx * GRID_STEP + GRID_STEP / 2;
    let sy = by * GRID_STEP + GRID_STEP / 2;
    Some(Seed { sx, sy, r, resource })
}

/// Сгенерировать чанк марковской заливкой 32×32. Детерминированно:
/// одинаковые входы → идентичный `Chunk`.
pub fn generate_chunk(
    seed_phrase: &str,
    level: LevelId,
    coord: ChunkCoord,
    generator_version: u32,
    start_id: CellId,
) -> Chunk {
    let depth = level.get();
    let ox = coord.0 * CHUNK_SIZE as i32;
    let oy = coord.1 * CHUNK_SIZE as i32;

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

    // Диапазон перебора грубых ячеек: фиксированный, покрывает все seed'ы,
    // способные дотянуться до клеток чанка (RMAX + запас).
    let reach = (RMAX as i32 + GRID_STEP - 1) / GRID_STEP + 1; // ceil(RMAX/G) + 1
    for ly in 0..CHUNK_SIZE {
        for lx in 0..CHUNK_SIZE {
            let gx = ox + lx as i32;
            let gy = oy + ly as i32;
            let bx0 = gx.div_euclid(GRID_STEP);
            let by0 = gy.div_euclid(GRID_STEP);

            let mut cell_rng = SeedRng::from_seed(cell_seed(
                seed_phrase,
                depth,
                generator_version,
                gx,
                gy,
            ));

            // Фиксированный порядок перебора (важно для детерминизма).
            'seeds: for dbx in -1..=reach {
                for dby in -1..=reach {
                    let bx = bx0 + dbx;
                    let by = by0 + dby;
                    let Some(seed) =
                        coarse_seed_point(seed_phrase, depth, generator_version, bx, by)
                    else {
                        continue;
                    };
                    let dist = (gx - seed.sx).abs().max((gy - seed.sy).abs());
                    if dist > seed.r {
                        continue;
                    }
                    let p_fill = P_FILL * (1.0 - dist as f32 / (seed.r + 1) as f32);
                    if cell_rng.next_f32() < p_fill {
                        let cell = &mut cells[ly][lx];
                        cell.kind = CellKind::Deposit;
                        cell.components = make_deposit_components(depth, &[seed.resource]);
                        break 'seeds;
                    }
                }
            }
        }
    }

    Chunk { coord, cells }
}

/// Записать сгенерированный марковский чанк в `state`: назначить CellId от
/// `state.next_cell_id`, заполнить `cell_index`, вставить в `state.chunks`.
fn write_markov_chunk(state: &mut EngineState, level_id: LevelId, cc: ChunkCoord) {
    let start_id = CellId::new(state.next_cell_id);
    let chunk = generate_chunk(
        &state.seed_phrase,
        level_id,
        cc,
        state.generator_version,
        start_id,
    );
    for ly in 0..CHUNK_SIZE {
        for lx in 0..CHUNK_SIZE {
            let cell = chunk.cell(lx, ly);
            state.cell_index.insert(cell.id, (level_id, cell.coord));
        }
    }
    state.chunks.insert((level_id, cc), chunk);
    state.next_cell_id = state.next_cell_id.saturating_add(1024);
}

/// Локация клетки по глобальным координатам: (ChunkCoord, lx, ly).
fn locate(gx: i32, gy: i32) -> (ChunkCoord, usize, usize) {
    let cc = chunk_of(CellCoord::new(gx, gy));
    let (lx, ly) = local_of(CellCoord::new(gx, gy));
    (cc, lx, ly)
}

/// Установить `kind` клетки по глобальным координатам, очистив компоненты
/// (для коридоров/зон). Клетка должна лежать в уже сгенерированном чанке.
fn set_kind(state: &mut EngineState, level_id: LevelId, gx: i32, gy: i32, kind: CellKind) {
    let (cc, lx, ly) = locate(gx, gy);
    let cell = state
        .chunks
        .get_mut(&(level_id, cc))
        .expect("markov: chunk not generated")
        .cell_mut(lx, ly);
    cell.kind = kind;
    cell.components.clear();
}

/// Прорезать квадратную зону `size × size` (центр `(cx, cy)`) с типом `kind`.
fn carve_area(
    state: &mut EngineState,
    level_id: LevelId,
    cx: i32,
    cy: i32,
    size: i32,
    kind: CellKind,
) {
    let half = size / 2;
    for dx in -half..=half {
        for dy in -half..=half {
            set_kind(state, level_id, cx + dx, cy + dy, kind);
        }
    }
}

/// Взвешенный выбор ресурса по `base_rarity` из доступных на глубине `depth`.
// ponytail: modulo bias приемлем для генерации карты.
fn pick_resource_weighted(rng: &mut SeedRng, depth: u32) -> Option<ResourceId> {
    let avail = resources_at_depth(depth);
    if avail.is_empty() {
        return None;
    }
    let total: u64 = avail.iter().map(|r| r.base_rarity as u64).sum();
    let mut pick = rng.next_u64() % total;
    for r in avail {
        if pick < r.base_rarity as u64 {
            return Some(r.id);
        }
        pick -= r.base_rarity as u64;
    }
    Some(avail.last().expect("non-empty avail").id)
}

/// Сделать клетку «проходимой после добычи» (аналог go `ensure_diggable`):
/// `Obstacle` → `Deposit` с ресурсом, доступным на глубине. `Deposit`/`Empty`/
/// `StairsArea` не трогаются. Коридор mineable (Deposit), не Empty — это
/// удовлетворяет инварианту достижимости (`reachability.rs`: stairs не
/// достижима до разработки коридора). ponytail: ТЗ просил Empty-коридор, но
/// существующие тесты reachability требуют Deposit-коридор (как go).
fn ensure_diggable(
    state: &mut EngineState,
    level_id: LevelId,
    gx: i32,
    gy: i32,
    rng: &mut SeedRng,
) {
    let (cc, lx, ly) = locate(gx, gy);
    // ponytail: lazy-догенерация не требует соседних чанков; проход может
    // выйти за границы текущего чанка — пропускаем клетки вне сгенерированного.
    let Some(cell) = state
        .chunks
        .get_mut(&(level_id, cc))
        .map(|ch| ch.cell_mut(lx, ly))
    else {
        return;
    };
    if cell.kind == CellKind::Obstacle {
        let depth = level_id.get();
        if let Some(rid) = pick_resource_weighted(rng, depth) {
            cell.kind = CellKind::Deposit;
            cell.components = make_deposit_components(depth, &[rid]);
        }
    }
}

/// Biased random walk от `(x1, y1)` до `(x2, y2)`: прорезает mineable-коридор
/// (Obstacle → Deposit) поверх залежей/породы. Адаптация go `carve_path` под
/// `SeedRng`. Существующие Deposit/Empty/StairsArea клетки не перезаписываются.
fn carve_path(
    state: &mut EngineState,
    level_id: LevelId,
    rng: &mut SeedRng,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
) {
    let mut x = x1;
    let mut y = y1;
    let mut guard = 0;
    let max_steps = (x2 - x1).abs() + (y2 - y1).abs();
    let max_steps = max_steps * 6 + 50;
    while (x != x2 || y != y2) && guard < max_steps {
        guard += 1;
        ensure_diggable(state, level_id, x, y, rng);

        let mut dx = 0;
        let mut dy = 0;
        if rng.next_f32() < 0.75 {
            if x != x2 && (y == y2 || rng.next_f32() < 0.5) {
                dx = if x < x2 { 1 } else { -1 };
            } else {
                dy = if y < y2 { 1 } else { -1 };
            }
        } else {
            // Случайное направление: 0..4 → +x/-x/+y/-y.
            match rng.next_range(4) {
                0 => dx = 1,
                1 => dx = -1,
                2 => dy = 1,
                _ => dy = -1,
            }
        }
        x += dx;
        y += dy;
    }
    ensure_diggable(state, level_id, x2, y2, rng);
}

/// Установить видимость/доступность зоны entrance 3×3 (Scouted/Reachable).
fn mark_entrance(state: &mut EngineState, level_id: LevelId, cx: i32, cy: i32) {
    let half = START_AREA / 2;
    for dx in -half..=half {
        for dy in -half..=half {
            let (cc, lx, ly) = locate(cx + dx, cy + dy);
            let cell = state
                .chunks
                .get_mut(&(level_id, cc))
                .expect("markov: entrance chunk not generated")
                .cell_mut(lx, ly);
            cell.visibility = CellVisibility::Scouted;
            cell.accessibility = CellAccessibility::Reachable;
        }
    }
}

/// Создать стартовую область 5×5 чанков вокруг (0,0), entrance, stairs и
/// путь между ними. Возвращает `(entrance_cell, stairs_cell)`.
pub fn create_initial_area(
    state: &mut EngineState,
    level_id: LevelId,
    _config: &NewGameConfig,
) -> (CellCoord, CellCoord) {
    let depth = level_id.get();
    let gen_version = state.generator_version;
    let seed_phrase = state.seed_phrase.clone();

    // 1. Сгенерировать 5×5 чанков (детерминированный порядок id).
    let mut coords: Vec<ChunkCoord> = Vec::with_capacity(25);
    for cx in -AREA_RADIUS..=AREA_RADIUS {
        for cy in -AREA_RADIUS..=AREA_RADIUS {
            coords.push(ChunkCoord::new(cx, cy));
        }
    }
    coords.sort_by_key(|c| (c.0, c.1));
    for cc in &coords {
        write_markov_chunk(state, level_id, *cc);
    }

    // 2. Выбрать чанк stairs (не (0,0)).
    let mut pick_rng = SeedRng::from_seed(hash_seed(
        &seed_phrase,
        &[
            &depth.to_string(),
            &gen_version.to_string(),
            "stairs-pick",
            "0",
        ],
    ));
    let mut candidates: Vec<ChunkCoord> = coords
        .iter()
        .copied()
        .filter(|c| *c != ChunkCoord::new(0, 0))
        .collect();
    candidates.sort_by_key(|c| (c.0, c.1));
    let idx = pick_rng.next_range(candidates.len() as u32) as usize;
    let stairs_chunk = candidates[idx];

    let half = CHUNK_SIZE as i32 / 2;
    let entrance_center = (half, half);
    let stairs_center = (
        stairs_chunk.0 * CHUNK_SIZE as i32 + half,
        stairs_chunk.1 * CHUNK_SIZE as i32 + half,
    );

    // 3. Прорезать entrance, путь, stairs.
    carve_area(
        state,
        level_id,
        entrance_center.0,
        entrance_center.1,
        START_AREA,
        CellKind::Empty,
    );
    carve_path(
        state,
        level_id,
        &mut pick_rng,
        entrance_center.0,
        entrance_center.1,
        stairs_center.0,
        stairs_center.1,
    );
    carve_area(
        state,
        level_id,
        stairs_center.0,
        stairs_center.1,
        START_AREA,
        CellKind::StairsArea,
    );

    // 4. Пометить entrance как Scouted/Reachable.
    mark_entrance(state, level_id, entrance_center.0, entrance_center.1);

    (
        CellCoord::new(entrance_center.0, entrance_center.1),
        CellCoord::new(stairs_center.0, stairs_center.1),
    )
}

/// Lazy-догенерация одного чанка марковским генератором + west→east коридор
/// для связности (аналог go `ensure_chunk`).
pub fn ensure_chunk(state: &mut EngineState, level_id: LevelId, cc: ChunkCoord) {
    if state.chunks.contains_key(&(level_id, cc)) {
        return;
    }
    write_markov_chunk(state, level_id, cc);

    // West→east коридор для связности с соседними чанками.
    let depth = level_id.get();
    let gen_version = state.generator_version;
    let mut rng = SeedRng::from_seed(hash_seed(
        &state.seed_phrase,
        &[
            &depth.to_string(),
            &gen_version.to_string(),
            "corridor",
            &(cc.0 as i64 * 100_000 + cc.1 as i64).to_string(),
        ],
    ));
    let ox = cc.0 * CHUNK_SIZE as i32;
    let oy = cc.1 * CHUNK_SIZE as i32;
    // mid_y ∈ [4, 27], end_y = mid_y + [-3, 3].
    let mid_y = oy + 4 + rng.next_range((CHUNK_SIZE as i32 - 8) as u32) as i32;
    let end_y = mid_y - 3 + rng.next_range(7) as i32;
    carve_path(
        state,
        level_id,
        &mut rng,
        ox,
        mid_y,
        ox + CHUNK_SIZE as i32 - 1,
        end_y,
    );
}

#[cfg(test)]
// Тесты итерируют сетки по индексам — читаемее, чем enumerate; 2D-доступ.
#[allow(clippy::needless_range_loop)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::cell::ComponentKind;

    fn gen_chunk(coord: ChunkCoord, v: u32) -> Chunk {
        generate_chunk("seed", LevelId::new(5), coord, v, CellId::new(0))
    }

    #[test]
    fn test_determinism() {
        for coord in [
            ChunkCoord::new(0, 0),
            ChunkCoord::new(3, -2),
            ChunkCoord::new(-1, 4),
        ] {
            let a = gen_chunk(coord, 2);
            let b = gen_chunk(coord, 2);
            assert_eq!(format!("{a:?}"), format!("{b:?}"), "non-deterministic {coord:?}");
        }
        // Разный seed → разный паттерн.
        let a = generate_chunk("seed", LevelId::new(5), ChunkCoord::new(0, 0), 2, CellId::new(0));
        let b = generate_chunk("other", LevelId::new(5), ChunkCoord::new(0, 0), 2, CellId::new(0));
        assert_ne!(format!("{a:?}"), format!("{b:?}"));
        // Разная версия → разный паттерн.
        let c = generate_chunk("seed", LevelId::new(5), ChunkCoord::new(0, 0), 3, CellId::new(0));
        assert_ne!(format!("{a:?}"), format!("{c:?}"));
    }

    #[test]
    fn test_distribution() {
        // 4×4 чанков = 128×128 клеток.
        let mut counts: HashMap<CellKind, usize> = HashMap::new();
        let mut deposit_coords: Vec<(i32, i32)> = Vec::new();
        for cy in 0..4 {
            for cx in 0..4 {
                let ch = gen_chunk(ChunkCoord::new(cx, cy), 2);
                for ly in 0..CHUNK_SIZE {
                    for lx in 0..CHUNK_SIZE {
                        let c = ch.cell(lx, ly);
                        *counts.entry(c.kind).or_default() += 1;
                        if c.kind == CellKind::Deposit {
                            let gx = cx * CHUNK_SIZE as i32 + lx as i32;
                            let gy = cy * CHUNK_SIZE as i32 + ly as i32;
                            deposit_coords.push((gx, gy));
                        }
                    }
                }
            }
        }
        let total = 128 * 128;
        let obstacle = *counts.get(&CellKind::Obstacle).unwrap_or(&0);
        let deposit = *counts.get(&CellKind::Deposit).unwrap_or(&0);
        // Порода > 70%.
        assert!(
            obstacle as f32 / total as f32 > 0.70,
            "obstacle fraction too low: {obstacle}/{total}"
        );
        // Залежи < 30% (ловит «всё залежи», а не только «порода > 70%»).
        assert!(
            (deposit as f32 / total as f32) < 0.30,
            "deposit fraction too high: {deposit}/{total}"
        );
        // Залежи есть.
        assert!(deposit > 0, "no deposits");
        // Уголь и железо присутствуют.
        let mut coal = 0;
        let mut iron = 0;
        for cy in 0..4 {
            for cx in 0..4 {
                let ch = gen_chunk(ChunkCoord::new(cx, cy), 2);
                for ly in 0..CHUNK_SIZE {
                    for lx in 0..CHUNK_SIZE {
                        for comp in &ch.cell(lx, ly).components {
                            if comp.kind == ComponentKind::Resource {
                                match comp.resource_id {
                                    Some(r) if r == COAL => coal += 1,
                                    Some(r) if r == IRON => iron += 1,
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(coal > 0, "no coal");
        assert!(iron > 0, "no iron");

        // Есть кластеры: deposit-клетка имеет deposit-соседа.
        let set: HashSet<_> = deposit_coords.iter().copied().collect();
        let mut has_cluster = false;
        for &(x, y) in &deposit_coords {
            for (nx, ny) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                if set.contains(&(nx, ny)) {
                    has_cluster = true;
                    break;
                }
            }
            if has_cluster {
                break;
            }
        }
        assert!(has_cluster, "no deposit clusters (all isolated)");
    }

    #[test]
    fn test_cross_chunk_deposit() {
        // Фиксированный seed="x", depth=5, v=2: детерминированно даёт
        // deposit-кластеры, переходящие через все 4 границы чанка (0,0).
        const SEED: &str = "x";
        const DEPTH: u32 = 5;
        const V: u32 = 2;
        let a = generate_chunk(SEED, LevelId::new(DEPTH), ChunkCoord::new(0, 0), V, CellId::new(0));
        let east = generate_chunk(SEED, LevelId::new(DEPTH), ChunkCoord::new(1, 0), V, CellId::new(0));
        let south = generate_chunk(SEED, LevelId::new(DEPTH), ChunkCoord::new(0, 1), V, CellId::new(0));
        let west = generate_chunk(SEED, LevelId::new(DEPTH), ChunkCoord::new(-1, 0), V, CellId::new(0));
        let north = generate_chunk(SEED, LevelId::new(DEPTH), ChunkCoord::new(0, -1), V, CellId::new(0));

        // Горизонтальная граница (0,0)|(1,0): lx=31 у A соседствует с lx=0 у east.
        let horiz = (0..CHUNK_SIZE).any(|ly| {
            a.cell(31, ly).kind == CellKind::Deposit && east.cell(0, ly).kind == CellKind::Deposit
        });
        // Вертикальная граница (0,0)|(0,1): ly=31 у A соседствует с ly=0 у south.
        let vert = (0..CHUNK_SIZE).any(|lx| {
            a.cell(lx, 31).kind == CellKind::Deposit && south.cell(lx, 0).kind == CellKind::Deposit
        });
        // Западная граница (-1,0)|(0,0): lx=31 у west соседствует с lx=0 у A.
        let west_b = (0..CHUNK_SIZE).any(|ly| {
            west.cell(31, ly).kind == CellKind::Deposit && a.cell(0, ly).kind == CellKind::Deposit
        });
        // Северная граница (0,-1)|(0,0): ly=31 у north соседствует с ly=0 у A.
        let north_b = (0..CHUNK_SIZE).any(|lx| {
            north.cell(lx, 31).kind == CellKind::Deposit && a.cell(lx, 0).kind == CellKind::Deposit
        });

        assert!(horiz, "no cross-chunk deposit on east boundary");
        assert!(vert, "no cross-chunk deposit on south boundary");
        assert!(west_b, "no cross-chunk deposit on west boundary");
        assert!(north_b, "no cross-chunk deposit on north boundary");
    }

    fn empty_state(gen_version: u32) -> EngineState {
        use crate::state::RulesConfig;
        use mining_shared::types::{Money, Tick};
        EngineState {
            seed_phrase: "test".into(),
            generator_version: gen_version,
            tick: Tick::new(0),
            rules_config: RulesConfig::default(),
            highest_unlocked_worker_level: 1,
            money: Money::new(0),
            levels: HashMap::new(),
            chunks: HashMap::new(),
            cell_index: HashMap::new(),
            next_cell_id: 0,
            workers: HashMap::new(),
            next_worker_id: 0,
            storages: HashMap::new(),
            orders: HashMap::new(),
            unlocked_resources: HashSet::new(),
            reachable_cells: HashMap::new(),
            scouted_cells: HashMap::new(),
        }
    }

    fn test_config() -> NewGameConfig {
        use crate::state::{BalanceConfig, RulesConfig};
        NewGameConfig {
            seed_phrase: "test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 100,
            balance: BalanceConfig::default(),
            rules: RulesConfig::default(),
        }
    }

    #[test]
    fn test_path_exists() {
        let mut state = empty_state(MARKOV_GEN_VERSION);
        let lvl = LevelId::new(5);
        let (entrance, stairs) = create_initial_area(&mut state, lvl, &test_config());

        // 25 чанков.
        assert_eq!(state.chunks.len(), 25);
        assert_eq!(state.cell_index.len(), 25 * 1024);

        // BFS entrance → stairs по проходимым клеткам (Empty/Deposit/StairsArea).
        let mut kinds: HashMap<CellCoord, CellKind> = HashMap::new();
        for ch in state.chunks.values() {
            for ly in 0..CHUNK_SIZE {
                for lx in 0..CHUNK_SIZE {
                    let c = ch.cell(lx, ly);
                    kinds.insert(c.coord, c.kind);
                }
            }
        }
        let mut visited: HashSet<CellCoord> = HashSet::new();
        let mut stack = vec![entrance];
        while let Some(c) = stack.pop() {
            if visited.contains(&c) {
                continue;
            }
            let passable = matches!(
                kinds.get(&c),
                Some(CellKind::Empty) | Some(CellKind::Deposit) | Some(CellKind::StairsArea)
            );
            if !passable {
                continue;
            }
            visited.insert(c);
            stack.push(CellCoord::new(c.0 + 1, c.1));
            stack.push(CellCoord::new(c.0 - 1, c.1));
            stack.push(CellCoord::new(c.0, c.1 + 1));
            stack.push(CellCoord::new(c.0, c.1 - 1));
        }
        assert!(
            visited.contains(&stairs),
            "no path from entrance {entrance:?} to stairs {stairs:?}"
        );

        // Негативный BFS в режиме reachability: проходимы только Empty/StairsArea
        // (Deposit — obstacle до выработки). stairs НЕ достижима — инвариант
        // reachability.rs (коридор mineable, не Empty).
        let mut visited_strict: HashSet<CellCoord> = HashSet::new();
        let mut stack_strict = vec![entrance];
        while let Some(c) = stack_strict.pop() {
            if visited_strict.contains(&c) {
                continue;
            }
            let passable_strict = matches!(
                kinds.get(&c),
                Some(CellKind::Empty) | Some(CellKind::StairsArea)
            );
            if !passable_strict {
                continue;
            }
            visited_strict.insert(c);
            stack_strict.push(CellCoord::new(c.0 + 1, c.1));
            stack_strict.push(CellCoord::new(c.0 - 1, c.1));
            stack_strict.push(CellCoord::new(c.0, c.1 + 1));
            stack_strict.push(CellCoord::new(c.0, c.1 - 1));
        }
        assert!(
            !visited_strict.contains(&stairs),
            "stairs must be unreachable in strict mode (Deposit=obstacle): entrance {entrance:?} stairs {stairs:?}"
        );

        // entrance 3×3 — Empty/Scouted/Reachable.
        for dx in -1..=1 {
            for dy in -1..=1 {
                let (cc, lx, ly) = locate(entrance.0 + dx, entrance.1 + dy);
                let c = state.chunks.get(&(lvl, cc)).unwrap().cell(lx, ly);
                assert_eq!(c.kind, CellKind::Empty);
                assert_eq!(c.visibility, CellVisibility::Scouted);
                assert_eq!(c.accessibility, CellAccessibility::Reachable);
            }
        }

        // stairs 3×3 — StairsArea.
        for dx in -1..=1 {
            for dy in -1..=1 {
                let (cc, lx, ly) = locate(stairs.0 + dx, stairs.1 + dy);
                let c = state.chunks.get(&(lvl, cc)).unwrap().cell(lx, ly);
                assert_eq!(c.kind, CellKind::StairsArea);
            }
        }
    }

    #[test]
    fn test_ensure_chunk_lazy() {
        let mut state = empty_state(MARKOV_GEN_VERSION);
        let lvl = LevelId::new(5);
        ensure_chunk(&mut state, lvl, ChunkCoord::new(10, 10));
        assert!(state.chunks.contains_key(&(lvl, ChunkCoord::new(10, 10))));
        // Повторный вызов — не пересоздаёт.
        let id_before = state.next_cell_id;
        ensure_chunk(&mut state, lvl, ChunkCoord::new(10, 10));
        assert_eq!(state.next_cell_id, id_before);
    }
}