use mining_shared::{
    errors::EngineError,
    ids::{OrderId, ResourceId},
    types::{Money, Tick},
};

use crate::{
    commands::ApplyResult,
    simulation::storage,
    state::{BalanceConfig, EngineState, GamePhase, OrderRequirement, OrderState, OrderStatus},
};

pub fn ensure_available_order(state: &mut EngineState) {
    let has_available = state
        .orders
        .values()
        .any(|o| o.status == OrderStatus::Available);
    if has_available {
        return;
    }
    let next = state
        .orders
        .keys()
        .map(|id| id.get())
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let order_lifetime_ticks = BalanceConfig::default().order_lifetime_ticks;
    let amount = 10 + (state.tick.get() / order_lifetime_ticks) % 25;
    let reward = (amount as i64).saturating_mul(25);
    let id = OrderId::new(next);
    state.orders.insert(
        id,
        OrderState {
            id,
            requirements: vec![OrderRequirement {
                resource_id: ResourceId::new(1),
                amount,
            }],
            reward_money: Money::new(reward),
            status: OrderStatus::Available,
            expires_at_tick: Tick::new(state.tick.get().saturating_add(order_lifetime_ticks)),
            priority: 0,
        },
    );
}

pub fn expire_orders(state: &mut EngineState) {
    let now = state.tick.get();
    for order in state.orders.values_mut() {
        if order.status == OrderStatus::Available && order.expires_at_tick.get() <= now {
            order.status = OrderStatus::Expired;
        }
    }
}

pub fn accept_order(state: &mut EngineState, order_id: OrderId) -> ApplyResult {
    if state.phase != GamePhase::ShiftPlanning {
        return err(EngineError::InvalidPhase);
    }
    let Some(order) = state.orders.get(&order_id).cloned() else {
        return err(EngineError::NotFound);
    };
    if order.status != OrderStatus::Available {
        return err(EngineError::InvalidCommand);
    }
    if can_fulfill(state, &order.requirements) {
        fulfill_requirements(state, &order.requirements);
        if let Some(order) = state.orders.get_mut(&order_id) {
            order.status = OrderStatus::Completed;
        }
        state.money = Money::new(state.money.get().saturating_add(order.reward_money.get()));
    } else if let Some(order) = state.orders.get_mut(&order_id) {
        order.status = OrderStatus::Accepted;
    }
    ok()
}

pub fn decline_order(state: &mut EngineState, order_id: OrderId) -> ApplyResult {
    if state.phase != GamePhase::ShiftPlanning {
        return err(EngineError::InvalidPhase);
    }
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
    if order.status != OrderStatus::Accepted {
        return err(EngineError::InvalidCommand);
    }
    order.priority = priority;
    ok()
}

pub fn distribute_to_active_orders(state: &mut EngineState) {
    let mut active: Vec<_> = state
        .orders
        .values()
        .filter(|o| o.status == OrderStatus::Accepted)
        .cloned()
        .collect();
    active.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.id.cmp(&b.id)));
    for order in active {
        if can_fulfill(state, &order.requirements) {
            fulfill_requirements(state, &order.requirements);
            if let Some(stored) = state.orders.get_mut(&order.id) {
                stored.status = OrderStatus::Completed;
            }
            state.money = Money::new(state.money.get().saturating_add(order.reward_money.get()));
        }
    }
}

fn can_fulfill(state: &EngineState, requirements: &[OrderRequirement]) -> bool {
    requirements
        .iter()
        .all(|r| storage::stored_amount(state, r.resource_id) >= r.amount)
}

fn fulfill_requirements(state: &mut EngineState, requirements: &[OrderRequirement]) {
    for req in requirements {
        storage::remove_from_storage(state, req.resource_id, req.amount);
    }
}

fn ok() -> ApplyResult {
    ApplyResult {
        ok: true,
        error: None,
        remaining_ticks: 0,
        events: Vec::new(),
    }
}

fn err(error: EngineError) -> ApplyResult {
    ApplyResult {
        ok: false,
        error: Some(error),
        remaining_ticks: 0,
        events: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    use mining_shared::{ids::StorageId, types::Tick};

    use crate::state::StorageState;

    fn state() -> EngineState {
        EngineState {
            seed_phrase: "test".into(),
            generator_version: 1,
            tick: Tick::new(0),
            phase: GamePhase::ShiftPlanning,
            money: Money::new(0),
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
                    capacity: 100,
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
    fn order_generation_and_expiration() {
        let mut state = state();
        ensure_available_order(&mut state);
        assert_eq!(state.orders.len(), 1);
        state.tick = Tick::new(300);
        expire_orders(&mut state);
        assert_eq!(state.orders[&OrderId::new(1)].status, OrderStatus::Expired);
    }

    #[test]
    fn accept_order_instant_complete_when_resources_exist() {
        let mut state = state();
        let order = OrderState {
            id: OrderId::new(7),
            requirements: vec![OrderRequirement {
                resource_id: ResourceId::new(1),
                amount: 20,
            }],
            reward_money: Money::new(500),
            status: OrderStatus::Available,
            expires_at_tick: Tick::new(100),
            priority: 0,
        };
        state.orders.insert(order.id, order);
        assert!(accept_order(&mut state, OrderId::new(7)).ok);
        assert_eq!(
            state.orders[&OrderId::new(7)].status,
            OrderStatus::Completed
        );
        assert_eq!(storage::stored_amount(&state, ResourceId::new(1)), 30);
        assert_eq!(state.money, Money::new(500));
    }

    #[test]
    fn active_orders_complete_by_priority() {
        let mut state = state();
        for (id, priority) in [(1, 1), (2, 5)] {
            state.orders.insert(
                OrderId::new(id),
                OrderState {
                    id: OrderId::new(id),
                    requirements: vec![OrderRequirement {
                        resource_id: ResourceId::new(1),
                        amount: 40,
                    }],
                    reward_money: Money::new(100),
                    status: OrderStatus::Accepted,
                    expires_at_tick: Tick::new(100),
                    priority,
                },
            );
        }
        distribute_to_active_orders(&mut state);
        assert_eq!(
            state.orders[&OrderId::new(2)].status,
            OrderStatus::Completed
        );
        assert_eq!(state.orders[&OrderId::new(1)].status, OrderStatus::Accepted);
    }
}
