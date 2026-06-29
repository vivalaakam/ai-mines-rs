// Координаты и скалярные newtypes (TASKS.md T1.1).

/// Координаты чанка в сетке уровня (i32, i32).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkCoord(pub i32, pub i32);

impl ChunkCoord {
    #[inline]
    pub const fn new(x: i32, y: i32) -> Self {
        Self(x, y)
    }

    #[inline]
    pub const fn x(self) -> i32 {
        self.0
    }

    #[inline]
    pub const fn y(self) -> i32 {
        self.1
    }
}

/// Координаты клетки в сетке уровня (i32, i32).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellCoord(pub i32, pub i32);

impl CellCoord {
    #[inline]
    pub const fn new(x: i32, y: i32) -> Self {
        Self(x, y)
    }

    #[inline]
    pub const fn x(self) -> i32 {
        self.0
    }

    #[inline]
    pub const fn y(self) -> i32 {
        self.1
    }
}

/// Деньги в центах (i64; может быть отрицательным — штрафы/долги).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Money(pub i64);

impl Money {
    #[inline]
    pub const fn new(cents: i64) -> Self {
        Self(cents)
    }

    #[inline]
    pub const fn get(self) -> i64 {
        self.0
    }
}

impl From<i64> for Money {
    #[inline]
    fn from(cents: i64) -> Self {
        Self(cents)
    }
}

impl From<Money> for i64 {
    #[inline]
    fn from(value: Money) -> Self {
        value.0
    }
}

/// Игровой тик (1 tick = 1 секунда; смена = 300 ticks, SYSTEM.md §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Tick(pub u64);

impl Tick {
    #[inline]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for Tick {
    #[inline]
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<Tick> for u64 {
    #[inline]
    fn from(value: Tick) -> Self {
        value.0
    }
}
