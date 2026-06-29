# Persistence — ai-mines-rs

> SQLite-адаптер сохранения и загрузки. Источник требований: `SYSTEM.md`
> (§13:314–360, §14:362–375, §16.5:473–489), `REQUIREMENTS.md`:101–107,
> `docs/engine-api.md` (состав `EngineState`). Crate: `mining_persistence_sqlite`.

## Принципы

- Для MVP используется SQLite (`SYSTEM.md`:316). Runtime — `rusqlite`
  (открытый вопрос, `TASKS.md`:488; T8.1).
- Сохранение **структурное**, не одним JSON-blob (`SYSTEM.md`:318,
  `REQUIREMENTS.md`:103). Доменная модель engine отражена в отдельных
  таблицах. JSON допускается **только для второстепенных метаданных**
  (`REQUIREMENTS.md`:103).
- **Engine не зависит от SQLite** (`SYSTEM.md`:354,489; `REQUIREMENTS.md`:105).
  Engine ничего не знает про SQLite-драйвер, схему или адаптер. Сохранение и
  загрузка выполняются отдельным адаптером `mining_persistence_sqlite`.
- Save-state обязан хранить все сгенерированные чанки и состояние всех клеток
  (тип, компоненты, остатки, видимость, достижимость, занятость, прогресс
  разработки). При загрузке игра **не пересоздаёт** уже сгенерированную карту
  поверх сохранённых данных (`REQUIREMENTS.md`:101).
- Engine не пишет в SQLite сам: в конце смены он возвращает событие
  `autosave_requested`, application layer обрабатывает его и вызывает адаптер
  (`SYSTEM.md`:369–375, `REQUIREMENTS.md`:107; см. раздел «Автосейв» ниже).

## Таблицы SQLite

Минимальный набор таблиц зафиксирован источниками (`SYSTEM.md`:322,
`TASKS.md` T8.1:381): `saves`, `levels`, `chunks`, `cells`, `cell_components`,
`workers`, `storages`, `orders`, `order_requirements`. Конкретные колонки в
источниках не заданы — схема ниже **выведена** из состава `EngineState`
(`docs/engine-api.md`:181–194) и доменных правил (`REQUIREMENTS.md`,
`docs/game-design.md`); источник истины для полей состояния — `engine-api.md`.

Типы — SQLite-идиоматичные: `INTEGER` для u32/i64/u64 newtype (`ResourceId`,
`CellId`, … — `TASKS.md` T1.1), `TEXT` для `String`/enum-значений/seed,
`REAL` для `f32`. Enum-значения хранятся строками (читаемо для миграций/дебага;
это не JSON-blob — `REQUIREMENTS.md`:103 требует не хранить **состояние** одним
blob, enum-колонки требованию не противоречат).

### `saves` — мета-строка текущего сохранения (одна строка на слот)

```sql
CREATE TABLE saves (
  id                INTEGER PRIMARY KEY,      -- save slot id
  seed_phrase       TEXT NOT NULL,             -- EngineState.seed_phrase
  generator_version INTEGER NOT NULL,         -- u32, EngineState.generator_version
  tick              INTEGER NOT NULL,          -- u64, EngineState.tick (Tick)
  phase             TEXT NOT NULL,             -- 'shift_running' | 'shift_planning'
  money_cents       INTEGER NOT NULL,          -- i64, EngineState.money (Money)
  created_at        INTEGER NOT NULL,          -- unix ts, метаданные
  updated_at        INTEGER NOT NULL           -- unix ts, метаданные
);
```

`created_at`/`updated_at` — второстепенные метаданные (`REQUIREMENTS.md`:103).

### `levels` — открытые уровни

```sql
CREATE TABLE levels (
  level_id        INTEGER PRIMARY KEY,    -- LevelId (u32); = depth
  size            INTEGER NOT NULL,         -- расчётный размер уровня
  start_cell_x    INTEGER NOT NULL,        -- i32, центр стартовой зоны 3×3
  start_cell_y    INTEGER NOT NULL,
  descent_cell_x  INTEGER NOT NULL,        -- i32, клетка зоны спуска 3×3
  descent_cell_y  INTEGER NOT NULL,
  is_current      INTEGER NOT NULL DEFAULT 0  -- 1 если активный уровень спуска
);
```

Точные поля уровня согласуются с реализацией `mining_engine::state` (T2.1).

### `chunks` — сгенерированные чанки (lazy generation; при загрузке не пересоздаются)

```sql
CREATE TABLE chunks (
  level_id  INTEGER NOT NULL,
  chunk_x   INTEGER NOT NULL,             -- i32 (ChunkCoord)
  chunk_y   INTEGER NOT NULL,             -- i32
  generated INTEGER NOT NULL DEFAULT 1,   -- флаг наличия (для lazy догенерации)
  PRIMARY KEY (level_id, chunk_x, chunk_y),
  FOREIGN KEY (level_id) REFERENCES levels(level_id)
);
```

### `cells` — клетки (тип, видимость, достижимость, занятость, прогресс)

```sql
CREATE TABLE cells (
  cell_id                INTEGER PRIMARY KEY,  -- CellId
  level_id               INTEGER NOT NULL,
  coord_x                INTEGER NOT NULL,     -- i32 (CellCoord)
  coord_y                INTEGER NOT NULL,     -- i32
  cell_type              TEXT NOT NULL,        -- 'empty'|'deposit'|'obstacle'|'stairs_area'
  visibility             TEXT NOT NULL,        -- 'unknown' | 'scouted'
  reachable              INTEGER NOT NULL DEFAULT 0,  -- bool, достижимость
  occupied_by_worker_id  INTEGER,             -- WorkerId, занятость (NULL если свободна)
  progress               INTEGER NOT NULL DEFAULT 0,  -- выработано (прогресс разработки)
  work_target            INTEGER NOT NULL DEFAULT 0,  -- целевая трудоёмкость клетки
  FOREIGN KEY (level_id) REFERENCES levels(level_id)
);
CREATE INDEX idx_cells_level_coord ON cells(level_id, coord_x, coord_y);
```

- `reachable` хранит множество `reachable_cells` (`docs/engine-api.md`:199);
  scouted-зона — через `visibility = 'scouted'`.
- `occupied_by_worker_id` — денормализованный индекс для `GetCellInfo`;
  источник истины занятости — `workers.assigned_cell_id`; при сборке
  `EngineState` занятость восстанавливается из `workers`.
- Точная модель прогресса разработки определяется реализацией engine
  (T2.1/T4.4); схема следует ей. Если engine хранит прогресс иначе (только
  `remaining_amount` по компонентам), `progress`/`work_target` избыточны и
  опускаются.

### `cell_components` — компоненты клетки (порода + ресурсы, остатки, доли)

```sql
CREATE TABLE cell_components (
  id                INTEGER PRIMARY KEY AUTOINCREMENT,
  cell_id           INTEGER NOT NULL,
  resource_id       INTEGER,               -- NULL для породы (rock); u32 для ресурса
  is_rock           INTEGER NOT NULL DEFAULT 0,  -- bool: компонент — порода
  initial_amount    INTEGER NOT NULL,       -- u64, исходный объём
  remaining_amount  INTEGER NOT NULL,       -- u64, остаток (REQUIREMENTS.md:101 «остатки»)
  ratio             REAL NOT NULL,          -- f32, доля в клетке
  FOREIGN KEY (cell_id) REFERENCES cells(cell_id)
);
CREATE INDEX idx_cell_components_cell ON cell_components(cell_id);
```

### `workers` — работники

```sql
CREATE TABLE workers (
  worker_id          INTEGER PRIMARY KEY,  -- WorkerId
  level              INTEGER NOT NULL,      -- u32, уровень работника (1..N)
  state              TEXT NOT NULL,          -- 'idle'|'working'|'blocked_by_storage'
  assigned_cell_id   INTEGER,              -- CellId, назначение (NULL если свободен)
  FOREIGN KEY (assigned_cell_id) REFERENCES cells(cell_id)
);
```

### `storages` — склады (один склад = один ресурс)

```sql
CREATE TABLE storages (
  storage_id     INTEGER PRIMARY KEY,   -- StorageId
  resource_id    INTEGER NOT NULL,       -- ResourceId (u32)
  upgrade_level  INTEGER NOT NULL,       -- u32, уровень улучшения
  capacity        INTEGER NOT NULL,       -- u64, вместимость
  stored_amount   INTEGER NOT NULL        -- u64, заполнено
);
CREATE INDEX idx_storages_resource ON storages(resource_id);
```

### `orders` — заказы

```sql
CREATE TABLE orders (
  order_id            INTEGER PRIMARY KEY,  -- OrderId
  reward_money_cents  INTEGER NOT NULL,     -- i64 (Money)
  state               TEXT NOT NULL,         -- 'available'|'accepted'|'completed'|'expired'|'declined'
  expires_at_tick     INTEGER NOT NULL,      -- u64 (Tick), дедлайн
  priority            INTEGER NOT NULL DEFAULT 0  -- u32, приоритет игрока
);
```

### `order_requirements` — требования заказов

```sql
CREATE TABLE order_requirements (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  order_id     INTEGER NOT NULL,
  resource_id  INTEGER NOT NULL,        -- ResourceId (u32)
  amount       INTEGER NOT NULL,         -- u64, требуемое количество
  FOREIGN KEY (order_id) REFERENCES orders(order_id)
);
CREATE INDEX idx_order_requirements_order ON order_requirements(order_id);
```

### `unlocked_resources` — открытые ресурсы

`EngineState.unlocked_resources` (`engine-api.md`:193) требует места хранения,
но **не входит** в минимальный список из 9 таблиц (`SYSTEM.md`:322). Вариант
(рекомендация): отдельная таблица — расширение минимального списка (источники
задают «минимальные таблицы», расширение допустимо). Альтернатива — хранить как
JSON-метаданные в `saves` (допустимо по `REQUIREMENTS.md`:103, менее
структурно). Решение фиксируется при реализации T8.1.

```sql
CREATE TABLE unlocked_resources (
  resource_id  INTEGER PRIMARY KEY,   -- ResourceId (u32)
  unlocked_at  INTEGER NOT NULL        -- u64 Tick, метаданные
);
```

## Адаптер: API

`mining_persistence_sqlite` — отдельный crate (`SYSTEM.md`:475–489).
Отвечает за: миграции, чтение таблиц, сборку `EngineState`, создание engine из
состояния, сохранение `EngineState` (`TASKS.md` T8.1–T8.4).

```rust
pub struct PersistenceAdapter;

impl PersistenceAdapter {
    /// Сохранить актуальный EngineState в SQLite (T8.3, T8.4).
    pub fn save(state: &EngineState, db_path: &str) -> Result<()>;

    /// Прочитать SQLite → собрать EngineState (T8.2, T8.4).
    pub fn load(db_path: &str) -> Result<EngineState>;
}
```

Поток загрузки (`SYSTEM.md`:357–360, `REQUIREMENTS.md`:105):

```
SQLite ──load(db_path)──▶ EngineState ──GameEngineImpl::from_state(state)──▶ engine
```

- `load` читает структурированные таблицы, собирает `EngineState` (поля —
  `engine-api.md`:181–194). При сборке **карта не пересоздаётся**: чанки и
  клетки берутся из таблиц `chunks`/`cells`/`cell_components`
  (`REQUIREMENTS.md`:101); `reachable_cells` и scouted-зона — из `cells`
  (`reachable`, `visibility`).
- Восстановление engine — `GameEngineImpl::from_state(state)`
  (`docs/engine-api.md`:22, `architecture.md`:98). Engine ничего не знает про
  SQLite.
- Занятость клеток восстанавливается из `workers.assigned_cell_id`
  (источник истины), `cells.occupied_by_worker_id` — производный индекс.

Поток сохранения:

```
engine.export_state() ──save(state, db_path)──▶ SQLite (структурно, по таблицам)
```

`save` разбирает `EngineState` по таблицам; миграции применяются перед записью
(T8.1). Каждое сохранение — полная перезапись доменных таблиц (MVP:
  транзакция; инкрементальные upsert/diff — при необходимости позже).

## Round-trip

`save → load` должен давать эквивалентный `EngineState` (`TASKS.md` T8.2,
T8.4: «save → load → state совпадает», «полный round-trip»). Тест
обязателен (`SYSTEM.md` §16.6; T10.1 — full save/load в середине игры):
создать engine → развить состояние → `export_state` → `save` → `load` →
`from_state` → `export_state` → сравнить поля.

## Автосейв после смены

Engine не пишет в SQLite сам (`SYSTEM.md`:369–371). Триггеры сохранения
(`SYSTEM.md`:364–367, `REQUIREMENTS.md`:107):

- **вручную** — по требованию игрока (команда `Save`, `engine-api.md`:84; в
  `shift_planning`); engine возвращает результат, application layer вызывает
  адаптер.
- **автоматически** — после каждой завершённой смены.

Автосейв оркестрируется событием, не прямым вызовом из engine:

```
mining_engine: смена завершена
    │  ApplyResult.events = [ AutosaveRequested { reason: ShiftCompleted } ]
    ▼
mining_bevy_app / application/  ──save(export_state(), db_path)──▶  mining_persistence_sqlite
                                                                    │
                                                                    ▼
                                                                SQLite (структурно)
```

- `EngineEvent::AutosaveRequested { reason: ShiftCompletedReason::ShiftCompleted }`
  — `docs/engine-api.md`:134–145. Возвращается в `ApplyResult.events` после
  завершения смены.
- Application layer (`crates/mining_bevy_app/src/application/`) ловит событие,
  получает `EngineState` через `engine.export_state()` и вызывает
  `PersistenceAdapter::save(state, db_path)`.
- Ребро `mining_bevy_app → mining_persistence_sqlite` разрешено **только** для
  этой оркестрации autosave; не для прямого доступа к игровому состоянию
  (`architecture.md`:55–67). Доступ к игровому состоянию — только через
  `engine.apply` / `engine.read`.