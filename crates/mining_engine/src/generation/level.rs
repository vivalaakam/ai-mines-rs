//! T3.4 — создание уровня: `size × size` чанков вокруг центра (0,0),
//! стартовая область 3×3, зона спуска 3×3 и гарантия пути start→stairs.
//!
//! Источник: docs/game-design.md:193-205, REQUIREMENTS.md, TASKS.md T3.4.
//!
//! Порядок укладки уровня поверх сгенерированных чанков:
//!   1. генерация `size × size` чанков (T3.3 `generate_chunk`);
//!   2. L-коридор от центра старта до центра спуска (Deposit, rock-only);
//!   3. стартовая зона 3×3 (Empty/Scouted/Reachable) — перекрывает конец коридора;
//!   4. зона спуска 3×3 (StairsArea/Unknown/Unreachable) — перекрывает второй конец.
//!
//! Коридор идёт ДО зон, поэтому зоны гарантированно перекрывают его концы и
//! не затираются разрабатываемыми клетками.

use mining_shared::{
    cell::{CellAccessibility, CellKind, CellVisibility},
    ids::{CellId, LevelId},
    types::{CellCoord, ChunkCoord},
};

use crate::generation::chunk::{CHUNK_SIZE, cell_coord, chunk_of, local_of};
use crate::generation::generator::{generate_chunk, make_deposit_components};
use crate::state::{CellState, EngineState, NewGameConfig};

/// Размер стартовой зоны и зоны спуска (квадрат `N × N`).
pub const START_AREA: usize = 3;
pub const STAIRS_AREA: usize = 3;

/// Локальный центр чанка (используется для размещения зон 3×3).
const LOCAL_CENTER: usize = CHUNK_SIZE / 2; // 16

/// Размер уровня по глубине: `clamp(base · mult^(depth-1), max)`.
///
/// Нижняя граница 3: при `size < 3` угловой чанк зоны спуска совпадает со
/// стартовым `(0,0)` (см. `create_level`), что нарушает требование «зона спуска
/// в нецентральном чанке» (docs/game-design.md:198). `base_level_size` стоит
/// держать `>= 3`; здесь минимум enforce'ится на случай `mult < 1` или малого base.
pub fn level_size(depth: u32, base: u32, mult: f32, max: u32) -> u32 {
    let mut s = base as f64;
    for _ in 0..depth.saturating_sub(1) {
        s *= mult as f64;
    }
    let s = s.floor() as u32;
    s.min(max).max(3)
}

/// Создать уровень `level_id` в `state`: сгенерировать чанки, проложить коридор,
/// выставить стартовую зону и зону спуска. Возвращает `(start_cell, descent_cell)`.
///
/// Обновляет `state.chunks`, `state.cell_index`, `state.next_cell_id`.
/// `state.levels` НЕ трогает — вызывающий вставляет `LevelState` отдельно.
pub fn create_level(
    state: &mut EngineState,
    level_id: LevelId,
    config: &NewGameConfig,
) -> (CellCoord, CellCoord) {
    let depth = level_id.get();
    let size = level_size(
        depth,
        config.base_level_size,
        config.level_size_multiplier,
        config.max_level_size,
    );
    let half = size as i32 / 2;
    let base = state.next_cell_id;

    // 1. Генерация size × size чанков вокруг центра (0,0).
    for iy in 0..size {
        for ix in 0..size {
            let coord = ChunkCoord::new(ix as i32 - half, iy as i32 - half);
            let chunk_idx = iy * size + ix;
            let start_id = CellId::new(base.saturating_add(chunk_idx.saturating_mul(1024)));
            let chunk = generate_chunk(
                &config.seed_phrase,
                level_id,
                coord,
                state.generator_version,
                start_id,
            );
            // Заполнение cell_index для всех 1024 клеток чанка.
            for ly in 0..CHUNK_SIZE {
                for lx in 0..CHUNK_SIZE {
                    let cell = chunk.cell(lx, ly);
                    state.cell_index.insert(cell.id, (level_id, cell.coord));
                }
            }
            state.chunks.insert((level_id, coord), chunk);
        }
    }
    state.next_cell_id = base.saturating_add(size.saturating_mul(size).saturating_mul(1024));

    // Координаты центров зон (глобальные).
    let start_chunk = ChunkCoord::new(0, 0);
    let stairs_chunk = ChunkCoord::new(size as i32 - 1 - half, size as i32 - 1 - half);
    let start_center = cell_coord(start_chunk, LOCAL_CENTER, LOCAL_CENTER);
    let descent_center = cell_coord(stairs_chunk, LOCAL_CENTER, LOCAL_CENTER);

    // 2. L-коридор от start_center до descent_center: сначала горизонталь по y,
    // затем вертикаль по x. Клетки коридора → Deposit (rock-only, разрабатываемые).
    carve_corridor(state, level_id, start_center, descent_center, depth);

    // 3. Стартовая зона 3×3 в чанке (0,0): Empty/Scouted/Reachable.
    set_zone(state, level_id, start_chunk, START_AREA, |c| {
        c.kind = CellKind::Empty;
        c.components = Vec::new();
        c.visibility = CellVisibility::Scouted;
        c.accessibility = CellAccessibility::Reachable;
        c.progress = 0;
        c.work_target = 0;
    });

    // 4. Зона спуска 3×3 в нецентральном угловом чанке: StairsArea/Unknown/Unreachable.
    set_zone(state, level_id, stairs_chunk, STAIRS_AREA, |c| {
        c.kind = CellKind::StairsArea;
        c.components = Vec::new();
        c.visibility = CellVisibility::Unknown;
        c.accessibility = CellAccessibility::Unreachable;
        c.progress = 0;
        c.work_target = 0;
    });

    (start_center, descent_center)
}

/// Прорезать L-коридор (ширина 1) между двумя глобальными координатами:
/// горизонталь по `start.1` от `start.0` до `descent.0`, затем вертикаль по
/// `descent.0` от `start.1` до `descent.1`. Клетки → Deposit с одним Rock
/// (разрабатываемая, ratio 1.0), Unknown/Unreachable. Концы перекрываются
/// зонами, выставленными ПОСЛЕ коридора.
fn carve_corridor(
    state: &mut EngineState,
    level: LevelId,
    start: CellCoord,
    descent: CellCoord,
    depth: u32,
) {
    let (sx, sy) = (start.0, start.1);
    let (dx, dy) = (descent.0, descent.1);
    // Горизонтальный сегмент: y = sy, x от sx до dx.
    let x_lo = sx.min(dx);
    let x_hi = sx.max(dx);
    for x in x_lo..=x_hi {
        set_cell_by_coord(state, level, CellCoord::new(x, sy), |c| {
            c.kind = CellKind::Deposit;
            c.components = make_deposit_components(depth, &[]);
            c.visibility = CellVisibility::Unknown;
            c.accessibility = CellAccessibility::Unreachable;
            c.progress = 0;
            c.work_target = 0;
        });
    }
    // Вертикальный сегмент: x = dx, y от sy до dy.
    let y_lo = sy.min(dy);
    let y_hi = sy.max(dy);
    for y in y_lo..=y_hi {
        set_cell_by_coord(state, level, CellCoord::new(dx, y), |c| {
            c.kind = CellKind::Deposit;
            c.components = make_deposit_components(depth, &[]);
            c.visibility = CellVisibility::Unknown;
            c.accessibility = CellAccessibility::Unreachable;
            c.progress = 0;
            c.work_target = 0;
        });
    }
}

/// Выставить зону `n × n` вокруг локального центра чанка `chunk` через
/// замыкание `f`. Инвариант: `n % 2 == 1` (чётное `n` сместит «центр»).
fn set_zone(
    state: &mut EngineState,
    level: LevelId,
    chunk: ChunkCoord,
    n: usize,
    f: impl Fn(&mut CellState),
) {
    let origin = LOCAL_CENTER - n / 2; // 15 для n=3
    for dy in 0..n {
        for dx in 0..n {
            let lx = origin + dx;
            let ly = origin + dy;
            if let Some(ch) = state.chunks.get_mut(&(level, chunk)) {
                f(ch.cell_mut(lx, ly));
            }
        }
    }
}

/// Применить замыкание к клетке по глобальной координате, если её чанк есть в
/// `state.chunks`. Хелпер для по-клеточной мутации без захвата borrow across calls.
fn set_cell_by_coord(
    state: &mut EngineState,
    level: LevelId,
    coord: CellCoord,
    f: impl FnOnce(&mut CellState),
) {
    let cc = chunk_of(coord);
    let (lx, ly) = local_of(coord);
    if let Some(ch) = state.chunks.get_mut(&(level, cc)) {
        f(ch.cell_mut(lx, ly));
    }
}

#[cfg(test)]
#[allow(clippy::needless_range_loop)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use crate::state::GamePhase;
    use mining_shared::cell::CellKind;
    use mining_shared::ids::LevelId;
    use mining_shared::types::{CellCoord, Money, Tick};

    fn test_config() -> NewGameConfig {
        NewGameConfig {
            seed_phrase: "test".into(),
            base_level_size: 5,
            level_size_multiplier: 1.10,
            max_level_size: 100,
            allow_worker_reassignment_during_shift: true,
            balance: crate::state::BalanceConfig::default(),
        }
    }

    fn empty_state() -> EngineState {
        EngineState {
            seed_phrase: "test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            phase: GamePhase::default(),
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

    #[test]
    fn level_size_formula() {
        // base=5, mult=1.10, max=100.
        assert_eq!(level_size(1, 5, 1.10, 100), 5);
        assert_eq!(level_size(2, 5, 1.10, 100), 5); // floor(5.5)=5
        // depth=10: 5·1.1^9 ≈ 11.7 → 11.
        let v10 = level_size(10, 5, 1.10, 100);
        assert!((10..=12).contains(&v10), "depth=10 size={v10}");
        // Clamp сверху: base=5, mult=2.0, max=8 → depth=3: 5·2·2=20 → 8.
        assert_eq!(level_size(3, 5, 2.0, 8), 8);
        // Нижняя граница: depth=1 всегда ≥1.
        assert!(level_size(1, 5, 1.10, 100) >= 1);
    }

    #[test]
    fn level_one_has_start_stairs_and_path() {
        let mut state = empty_state();
        let cfg = test_config();
        let (start_cell, descent_cell) = create_level(&mut state, LevelId::new(1), &cfg);

        // 5×5 = 25 чанков.
        assert_eq!(state.chunks.len(), 25);
        // cell_index и next_cell_id.
        assert_eq!(state.cell_index.len(), 25 * 1024);
        assert_eq!(state.next_cell_id, 25 * 1024);

        // Стартовая зона в чанке (0,0): 3×3 Empty/Scouted/Reachable.
        let start_chunk = state
            .chunks
            .get(&(LevelId::new(1), ChunkCoord::new(0, 0)))
            .expect("start chunk exists");
        for dy in 0..3 {
            for dx in 0..3 {
                let c = start_chunk.cell(15 + dx, 15 + dy);
                assert_eq!(c.kind, CellKind::Empty, "start cell ({dx},{dy}) not Empty");
                assert_eq!(c.visibility, CellVisibility::Scouted);
                assert_eq!(c.accessibility, CellAccessibility::Reachable);
                assert!(c.components.is_empty());
            }
        }
        assert_eq!(start_cell, cell_coord(ChunkCoord::new(0, 0), 16, 16));

        // Зона спуска: найдём чанк с StairsArea, убедимся что не (0,0) и связный 3×3.
        let mut stairs_chunk_opt: Option<ChunkCoord> = None;
        for ((_, cc), ch) in &state.chunks {
            let has =
                (0..32).any(|ly| (0..32).any(|lx| ch.cell(lx, ly).kind == CellKind::StairsArea));
            if has {
                stairs_chunk_opt = Some(*cc);
                break;
            }
        }
        let stairs_chunk = stairs_chunk_opt.expect("stairs chunk exists");
        assert_ne!(stairs_chunk, ChunkCoord::new(0, 0));
        let sch = state.chunks.get(&(LevelId::new(1), stairs_chunk)).unwrap();
        // Связный 3×3 блок StairsArea вокруг локального центра.
        for dy in 0..3 {
            for dx in 0..3 {
                let c = sch.cell(15 + dx, 15 + dy);
                assert_eq!(c.kind, CellKind::StairsArea);
                assert_eq!(c.visibility, CellVisibility::Unknown);
                assert_eq!(c.accessibility, CellAccessibility::Unreachable);
                assert!(c.components.is_empty());
            }
        }
        // Вне блока StairsArea быть не должно.
        let mut count = 0;
        for ly in 0..32 {
            for lx in 0..32 {
                if sch.cell(lx, ly).kind == CellKind::StairsArea {
                    count += 1;
                }
            }
        }
        assert_eq!(count, 9);
        assert_eq!(descent_cell, cell_coord(stairs_chunk, 16, 16));

        // Гарантия пути: BFS 4-связности от start_cell через {Empty, Deposit, StairsArea}.
        let mut kinds: HashMap<CellCoord, CellKind> = HashMap::new();
        for ((_, _), ch) in &state.chunks {
            for ly in 0..32 {
                for lx in 0..32 {
                    let c = ch.cell(lx, ly);
                    kinds.insert(c.coord, c.kind);
                }
            }
        }
        let reachable = bfs_reachable(&kinds, start_cell);
        assert!(
            reachable.contains(&descent_cell),
            "no path from {start_cell:?} to {descent_cell:?}"
        );
    }

    fn bfs_reachable(kinds: &HashMap<CellCoord, CellKind>, start: CellCoord) -> HashSet<CellCoord> {
        let mut visited: HashSet<CellCoord> = HashSet::new();
        let mut stack = vec![start];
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
        visited
    }

    #[test]
    fn descend_creates_next_level() {
        use crate::GameEngine;
        use crate::commands::EngineCommand;
        use crate::engine::GameEngineImpl;
        use crate::state::GamePhase;
        use mining_shared::ids::LevelId;

        let eng0 = GameEngineImpl::new(test_config());
        let mut state = eng0.export_state();
        // ShiftPlanning разрешает DescendToLevel.
        state.phase = GamePhase::ShiftPlanning;
        let mut eng = GameEngineImpl::from_state(state, test_config());

        let r = eng.apply(EngineCommand::DescendToLevel);
        assert!(r.ok, "DescendToLevel ok=false: {r:?}");
        assert!(r.error.is_none());

        let s = eng.export_state();
        assert!(s.levels.contains_key(&LevelId::new(2)));
        assert!(
            !s.levels[&LevelId::new(1)].is_current,
            "level 1 still current"
        );
        assert!(s.levels[&LevelId::new(2)].is_current, "level 2 not current");
        assert!(
            s.levels[&LevelId::new(2)].size >= s.levels[&LevelId::new(1)].size,
            "level size must not shrink"
        );

        // В ShiftRunning (фаза по умолчанию из new) — InvalidPhase.
        let eng_default = GameEngineImpl::new(test_config());
        let mut eng_default = eng_default;
        let r2 = eng_default.apply(EngineCommand::DescendToLevel);
        assert!(!r2.ok);
        assert_eq!(
            r2.error,
            Some(mining_shared::errors::EngineError::InvalidPhase)
        );
    }
}
