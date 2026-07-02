//! Конфигурация новой игры и правила баланса (parity с ai-mines-go/lua/config).

/// Конфигурация новой игры.
#[derive(Clone, Debug, PartialEq)]
pub struct NewGameConfig {
    /// Источник генерации всех уровней.
    pub seed_phrase: String,
    /// Базовый размер уровня (уровень 1).
    pub base_level_size: u32,
    /// Множитель роста размера уровня.
    pub level_size_multiplier: f32,
    /// Верхняя граница размера уровня.
    pub max_level_size: u32,
    /// Числовые коэффициенты баланса.
    pub balance: BalanceConfig,
    /// Правила заказов и таймингов (parity с lua/config/rules.lua).
    pub rules: RulesConfig,
}

impl NewGameConfig {
    pub const MVP_LEVEL_SIZE_MULTIPLIER: f32 = 1.10;
}

/// Кодовый balance config (parity с lua/config/balance.lua).
#[derive(Clone, Debug, PartialEq)]
pub struct BalanceConfig {
    /// Стартовые деньги новой игры.
    pub starting_money_cents: i64,
    /// Базовая цена работника уровня 1 (формула: base × level²).
    pub base_worker_price_cents: i64,
}

impl Default for BalanceConfig {
    fn default() -> Self {
        Self {
            starting_money_cents: 100,
            base_worker_price_cents: 50,
        }
    }
}

/// Режим распределения ресурсов между активными заказами.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OrderAllocationMode {
    #[default]
    Proportional,
    PriorityBased,
}

/// Правила заказов (parity с lua/config/rules.lua).
#[derive(Clone, Debug, PartialEq)]
pub struct RulesConfig {
    pub order_allocation_mode: OrderAllocationMode,
    pub order_arrival_interval_ticks: u64,
    pub order_arrival_chance: f32,
    pub order_shipment_interval_ticks: u64,
    pub max_available_orders: u32,
    pub order_lifetime_ticks: u64,
}

impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            order_allocation_mode: OrderAllocationMode::Proportional,
            order_arrival_interval_ticks: 100,
            order_arrival_chance: 0.5,
            order_shipment_interval_ticks: 50,
            max_available_orders: 3,
            order_lifetime_ticks: 1500,
        }
    }
}
