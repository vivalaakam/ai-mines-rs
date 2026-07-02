//! T2.1 — конфигурация новой игры (docs/engine-api.md:42-59).

/// Конфигурация новой игры.
///
/// Источник: docs/engine-api.md:42-59, TASKS.md T2.1.
/// Числовые коэффициенты баланса выносятся в `BalanceConfig` (T10.2).
#[derive(Clone, Debug, PartialEq)]
pub struct NewGameConfig {
    /// Источник генерации всех уровней; seed чанка =
    /// `seed_phrase + level_depth + chunk_x + chunk_y + generator_version`.
    pub seed_phrase: String,
    /// Базовый размер уровня (уровень 1).
    pub base_level_size: u32,
    /// Множитель роста размера уровня; MVP = 1.10 (REQUIREMENTS.md:63).
    pub level_size_multiplier: f32,
    /// Верхняя граница размера уровня.
    pub max_level_size: u32,
    /// Разрешено ли переназначать работников во время смены (T4.3).
    pub allow_worker_reassignment_during_shift: bool,
    /// Числовые коэффициенты баланса.
    pub balance: BalanceConfig,
}

impl NewGameConfig {
    /// MVP-значение `level_size_multiplier` (REQUIREMENTS.md:63).
    pub const MVP_LEVEL_SIZE_MULTIPLIER: f32 = 1.10;
}

/// Кодовый balance config для MVP.
#[derive(Clone, Debug, PartialEq)]
pub struct BalanceConfig {
    pub shift_ticks: u64,
    pub base_worker_price_cents: i64,
    pub base_storage_capacity: u64,
    pub storage_capacity_step: u64,
    pub order_lifetime_ticks: u64,
}

impl Default for BalanceConfig {
    fn default() -> Self {
        Self {
            shift_ticks: 300,
            base_worker_price_cents: 1000,
            base_storage_capacity: 100,
            storage_capacity_step: 100,
            order_lifetime_ticks: 300,
        }
    }
}
