//! Заказы: генерация, приём, отгрузка (parity с ai-mines-go/lua/simulation/orders.lua).

use std::collections::{HashMap, HashSet};

use mining_shared::{
    errors::EngineError,
    ids::{OrderId, ResourceId},
    resources::RESOURCES,
    types::{Money, Tick},
};

use crate::{
    commands::ApplyResult,
    generation::rng::{SeedRng, hash_seed},
    simulation::storage,
    state::{EngineState, OrderAllocationMode, OrderRequirement, OrderState, OrderStatus},
};

pub fn replenish(state: &mut EngineState) {
    while available_count(state) < state.rules_config.max_available_orders {
        generate_order(state);
    }
}

pub fn settle(state: &mut EngineState) -> usize {
    let mut events = 0usize;
    let tick = state.tick.get();
    let rules = state.rules_config.clone();

    for order in state.orders.values_mut() {
        if order.status == OrderStatus::Available && tick >= order.expires_at_tick.get() {
            order.status = OrderStatus::Expired;
            events += 1;
        }
    }

    if tick.is_multiple_of(rules.order_shipment_interval_ticks) {
        events += ship_accepted(state);
    }

    if tick.is_multiple_of(rules.order_arrival_interval_ticks)
        && available_count(state) < rules.max_available_orders
    {
        let mut rng = SeedRng::from_seed(hash_seed(
            &state.seed_phrase,
            &["order_arrival", &tick.to_string()],
        ));
        if rng.next_f32() < rules.order_arrival_chance {
            generate_order(state);
            events += 1;
        }
    }

    events
}

pub fn accept_order(state: &mut EngineState, order_id: OrderId) -> ApplyResult {
    let Some(order) = state.orders.get(&order_id).cloned() else {
        return err(EngineError::NotFound);
    };
    if order.status != OrderStatus::Available {
        return err(EngineError::InvalidCommand);
    }
    if can_fulfill_now(state, &order) {
        deliver_available(state, &order.id);
        if let Some(stored) = state.orders.get_mut(&order_id) {
            stored.status = OrderStatus::Completed;
        }
    } else if let Some(stored) = state.orders.get_mut(&order_id) {
        stored.status = OrderStatus::Accepted;
    }
    ok()
}

pub fn decline_order(state: &mut EngineState, order_id: OrderId) -> ApplyResult {
    let Some(order) = state.orders.get_mut(&order_id) else {
        return err(EngineError::NotFound);
    };
    if order.status != OrderStatus::Available {
        return err(EngineError::InvalidCommand);
    }
    order.status = OrderStatus::Declined;
    ok()
}

pub fn set_order_priority(
    state: &mut EngineState,
    order_id: OrderId,
    priority: u32,
) -> ApplyResult {
    let Some(order) = state.orders.get_mut(&order_id) else {
        return err(EngineError::NotFound);
    };
    if !matches!(order.status, OrderStatus::Available | OrderStatus::Accepted) {
        return err(EngineError::InvalidCommand);
    }
    order.priority = priority;
    ok()
}

fn available_count(state: &EngineState) -> u32 {
    state
        .orders
        .values()
        .filter(|o| o.status == OrderStatus::Available)
        .count() as u32
}

fn current_max_depth(state: &EngineState) -> u32 {
    state.levels.values().map(|l| l.id.get()).max().unwrap_or(1)
}

fn base_price(resource_id: ResourceId) -> i64 {
    RESOURCES
        .iter()
        .find(|r| r.id == resource_id)
        .map(|r| r.id.get() as i64)
        .unwrap_or(1)
}

fn order_price_per_unit(rng: &mut SeedRng, resource_id: ResourceId) -> i64 {
    let base = base_price(resource_id);
    let max = base.saturating_mul(3);
    let span = (max - base + 1).max(1) as u32;
    base + rng.next_range(span) as i64
}

fn pick_resource(rng: &mut SeedRng, depth: u32) -> Option<ResourceId> {
    let available: Vec<_> = RESOURCES.iter().filter(|r| depth >= r.min_depth).collect();
    if available.is_empty() {
        return None;
    }
    let total: u32 = available.iter().map(|r| r.base_rarity).sum();
    if total == 0 {
        return Some(available[0].id);
    }
    let mut roll = rng.next_range(total);
    for r in &available {
        if roll < r.base_rarity {
            return Some(r.id);
        }
        roll -= r.base_rarity;
    }
    Some(available.last().unwrap().id)
}

fn generate_order(state: &mut EngineState) -> OrderId {
    let next = state
        .orders
        .keys()
        .map(|id| id.get())
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let id = OrderId::new(next);
    let mut rng = SeedRng::from_seed(hash_seed(
        &state.seed_phrase,
        &["order", &id.get().to_string()],
    ));
    let depth = current_max_depth(state);
    let requirement_count = 1 + rng.next_range(2) as usize;
    let mut requirements = Vec::new();
    let mut used = HashSet::new();
    for _ in 0..requirement_count {
        if let Some(resource_id) = pick_resource(&mut rng, depth)
            && used.insert(resource_id)
        {
            let required_amount = 10 + rng.next_range(41) as u64;
            requirements.push(OrderRequirement {
                resource_id,
                required_amount,
                delivered_amount: 0,
                price_per_unit: order_price_per_unit(&mut rng, resource_id),
            });
        }
    }
    if requirements.is_empty() {
        requirements.push(OrderRequirement {
            resource_id: ResourceId::new(1),
            required_amount: 20,
            delivered_amount: 0,
            price_per_unit: order_price_per_unit(&mut rng, ResourceId::new(1)),
        });
    }
    let reward_money: i64 = requirements
        .iter()
        .map(|r| (r.required_amount as i64).saturating_mul(r.price_per_unit))
        .sum();
    let lifetime = state.rules_config.order_lifetime_ticks;
    state.orders.insert(
        id,
        OrderState {
            id,
            requirements,
            reward_money: Money::new(reward_money),
            status: OrderStatus::Available,
            expires_at_tick: Tick::new(state.tick.get().saturating_add(lifetime)),
            priority: 1,
        },
    );
    id
}

fn requirements_met(order: &OrderState) -> bool {
    order
        .requirements
        .iter()
        .all(|r| r.delivered_amount >= r.required_amount)
}

fn can_fulfill_now(state: &EngineState, order: &OrderState) -> bool {
    order.requirements.iter().all(|req| {
        let needed = req.required_amount.saturating_sub(req.delivered_amount);
        needed == 0 || storage::stored_amount(state, req.resource_id) >= needed
    })
}

fn deliver_available(state: &mut EngineState, order_id: &OrderId) {
    let Some(order) = state.orders.get(order_id).cloned() else {
        return;
    };
    for req in &order.requirements {
        let needed = req.required_amount.saturating_sub(req.delivered_amount);
        ship(state, order_id, req.resource_id, needed);
    }
}

fn ship(state: &mut EngineState, order_id: &OrderId, resource_id: ResourceId, amount: u64) {
    if amount == 0 {
        return;
    }
    let available = storage::stored_amount(state, resource_id);
    let whole_amount = amount.min(available);
    if whole_amount == 0 {
        return;
    }
    if !storage::remove_from_storage(state, resource_id, whole_amount) {
        return;
    }
    let Some(order) = state.orders.get_mut(order_id) else {
        return;
    };
    let Some(req) = order
        .requirements
        .iter_mut()
        .find(|r| r.resource_id == resource_id)
    else {
        return;
    };
    req.delivered_amount = req.delivered_amount.saturating_add(whole_amount);
    let payment = (whole_amount as i64).saturating_mul(req.price_per_unit);
    state.money = Money::new(state.money.get().saturating_add(payment));
}

fn ship_accepted(state: &mut EngineState) -> usize {
    let mut accepted: Vec<OrderState> = state
        .orders
        .values()
        .filter(|o| o.status == OrderStatus::Accepted)
        .cloned()
        .collect();
    if accepted.is_empty() {
        return 0;
    }
    accepted.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.id.cmp(&b.id)));

    if state.rules_config.order_allocation_mode == OrderAllocationMode::Proportional {
        let mut needed_by_resource: HashMap<ResourceId, u64> = HashMap::new();
        for order in &accepted {
            for req in &order.requirements {
                let needed = req.required_amount.saturating_sub(req.delivered_amount);
                if needed > 0 {
                    *needed_by_resource.entry(req.resource_id).or_default() += needed;
                }
            }
        }
        for (resource_id, total_needed) in needed_by_resource {
            let available_stock = storage::stored_amount(state, resource_id);
            if available_stock == 0 || total_needed == 0 {
                continue;
            }
            let share = (available_stock as f64 / total_needed as f64).min(1.0);
            for order in &accepted {
                for req in &order.requirements {
                    if req.resource_id == resource_id {
                        let remaining = req.required_amount.saturating_sub(req.delivered_amount);
                        let alloc = ((remaining as f64) * share).floor() as u64;
                        ship(state, &order.id, resource_id, alloc);
                    }
                }
            }
        }
    }

    for order in &accepted {
        deliver_available(state, &order.id);
        if let Some(stored) = state.orders.get_mut(&order.id)
            && requirements_met(stored)
        {
            stored.status = OrderStatus::Completed;
        }
    }

    accepted.len()
}

fn ok() -> ApplyResult {
    ApplyResult {
        ok: true,
        error: None,
        remaining_ticks: 0,
        events: Vec::new(),
        data: None,
    }
}

fn err(error: EngineError) -> ApplyResult {
    ApplyResult {
        ok: false,
        error: Some(error),
        remaining_ticks: 0,
        events: Vec::new(),
        data: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::ids::StorageId;

    use crate::state::{RulesConfig, StorageState};

    fn state() -> EngineState {
        EngineState {
            seed_phrase: "orders-test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            money: Money::new(0),
            rules_config: RulesConfig::default(),
            highest_unlocked_worker_level: 1,
            levels: HashMap::new(),
            chunks: HashMap::new(),
            cell_index: HashMap::new(),
            next_cell_id: 0,
            workers: HashMap::new(),
            next_worker_id: 0,
            storages: HashMap::from([(
                StorageId::new(1),
                StorageState {
                    id: StorageId::new(1),
                    resource_id: ResourceId::new(1),
                    upgrade_level: 1,
                    capacity: u64::MAX,
                    stored_amount: 50,
                },
            )]),
            orders: HashMap::new(),
            unlocked_resources: HashSet::new(),
            reachable_cells: HashMap::new(),
            scouted_cells: HashMap::new(),
        }
    }

    #[test]
    fn replenish_seeds_available_orders() {
        let mut state = state();
        replenish(&mut state);
        assert_eq!(available_count(&state), 3);
    }

    #[test]
    fn accept_order_instant_complete_when_resources_exist() {
        let mut state = state();
        let order = OrderState {
            id: OrderId::new(7),
            requirements: vec![OrderRequirement {
                resource_id: ResourceId::new(1),
                required_amount: 20,
                delivered_amount: 0,
                price_per_unit: 2,
            }],
            reward_money: Money::new(40),
            status: OrderStatus::Available,
            expires_at_tick: Tick::new(100),
            priority: 1,
        };
        state.orders.insert(order.id, order);
        assert!(accept_order(&mut state, OrderId::new(7)).ok);
        assert_eq!(
            state.orders[&OrderId::new(7)].status,
            OrderStatus::Completed
        );
        assert_eq!(storage::stored_amount(&state, ResourceId::new(1)), 30);
        assert_eq!(state.money, Money::new(40));
    }

    #[test]
    fn decline_does_not_refill_pool() {
        let mut state = state();
        replenish(&mut state);
        let id = *state.orders.keys().next().unwrap();
        assert!(decline_order(&mut state, id).ok);
        assert_eq!(available_count(&state), 2);
    }

    #[test]
    fn shipment_on_interval_pays_per_unit() {
        let mut state = state();
        state.tick = Tick::new(49);
        state.orders.insert(
            OrderId::new(1),
            OrderState {
                id: OrderId::new(1),
                requirements: vec![OrderRequirement {
                    resource_id: ResourceId::new(1),
                    required_amount: 40,
                    delivered_amount: 0,
                    price_per_unit: 2,
                }],
                reward_money: Money::new(80),
                status: OrderStatus::Accepted,
                expires_at_tick: Tick::new(1000),
                priority: 1,
            },
        );
        settle(&mut state);
        assert_eq!(state.money, Money::new(0));
        state.tick = Tick::new(50);
        settle(&mut state);
        assert!(state.money.get() > 0);
        assert!(state.orders[&OrderId::new(1)].requirements[0].delivered_amount > 0);
    }
}
