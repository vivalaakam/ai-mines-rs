use mining_shared::{
    errors::EngineError,
    ids::{ResourceId, StorageId},
};

use crate::{
    commands::ApplyResult,
    state::{BalanceConfig, EngineState, GamePhase, StorageState},
};

pub fn total_capacity(state: &EngineState, resource_id: ResourceId) -> u64 {
    state
        .storages
        .values()
        .filter(|s| s.resource_id == resource_id)
        .map(|s| s.capacity)
        .sum()
}

pub fn free_capacity(state: &EngineState, resource_id: ResourceId) -> u64 {
    state
        .storages
        .values()
        .filter(|s| s.resource_id == resource_id)
        .map(|s| s.capacity.saturating_sub(s.stored_amount))
        .sum()
}

pub fn stored_amount(state: &EngineState, resource_id: ResourceId) -> u64 {
    state
        .storages
        .values()
        .filter(|s| s.resource_id == resource_id)
        .map(|s| s.stored_amount)
        .sum()
}

pub fn add_to_storage(state: &mut EngineState, resource_id: ResourceId, mut amount: u64) -> u64 {
    let mut stored = 0;
    let mut storages: Vec<_> = state.storages.values_mut().collect();
    storages.sort_by_key(|s| s.id);
    for storage in storages {
        if amount == 0 {
            break;
        }
        if storage.resource_id != resource_id {
            continue;
        }
        let put = amount.min(storage.capacity.saturating_sub(storage.stored_amount));
        storage.stored_amount = storage.stored_amount.saturating_add(put);
        amount -= put;
        stored += put;
    }
    stored
}

pub fn remove_from_storage(
    state: &mut EngineState,
    resource_id: ResourceId,
    mut amount: u64,
) -> bool {
    if stored_amount(state, resource_id) < amount {
        return false;
    }
    let mut storages: Vec<_> = state.storages.values_mut().collect();
    storages.sort_by_key(|s| s.id);
    for storage in storages {
        if amount == 0 {
            break;
        }
        if storage.resource_id != resource_id {
            continue;
        }
        let take = amount.min(storage.stored_amount);
        storage.stored_amount -= take;
        amount -= take;
    }
    true
}

pub fn buy_storage(state: &mut EngineState, resource_id: ResourceId) -> ApplyResult {
    if state.phase != GamePhase::ShiftPlanning {
        return err(EngineError::InvalidPhase);
    }
    let next = state
        .storages
        .keys()
        .map(|id| id.get())
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let id = StorageId::new(next);
    state.storages.insert(
        id,
        StorageState {
            id,
            resource_id,
            upgrade_level: 1,
            capacity: BalanceConfig::default().base_storage_capacity,
            stored_amount: 0,
        },
    );
    ok()
}

pub fn upgrade_storage(state: &mut EngineState, storage_id: StorageId) -> ApplyResult {
    if state.phase != GamePhase::ShiftPlanning {
        return err(EngineError::InvalidPhase);
    }
    let Some(storage) = state.storages.get_mut(&storage_id) else {
        return err(EngineError::NotFound);
    };
    storage.upgrade_level = storage.upgrade_level.saturating_add(1);
    storage.capacity = storage
        .capacity
        .saturating_add(BalanceConfig::default().storage_capacity_step);
    ok()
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

    use mining_shared::types::{Money, Tick};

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
            storages: HashMap::new(),
            orders: HashMap::new(),
            unlocked_resources: HashSet::new(),
            reachable_cells: HashMap::new(),
            scouted_cells: HashMap::new(),
        }
    }

    #[test]
    fn capacity_sums_per_resource() {
        let mut state = state();
        assert!(buy_storage(&mut state, ResourceId::new(1)).ok);
        assert!(buy_storage(&mut state, ResourceId::new(1)).ok);
        assert_eq!(total_capacity(&state, ResourceId::new(1)), 200);
    }

    #[test]
    fn buy_and_upgrade_grow_capacity() {
        let mut state = state();
        assert!(buy_storage(&mut state, ResourceId::new(2)).ok);
        let id = StorageId::new(1);
        assert_eq!(state.storages[&id].capacity, 100);
        assert!(upgrade_storage(&mut state, id).ok);
        assert_eq!(state.storages[&id].upgrade_level, 2);
        assert_eq!(state.storages[&id].capacity, 200);
    }

    #[test]
    fn storage_add_is_partial_when_full() {
        let mut state = state();
        buy_storage(&mut state, ResourceId::new(1));
        assert_eq!(add_to_storage(&mut state, ResourceId::new(1), 150), 100);
        assert_eq!(free_capacity(&state, ResourceId::new(1)), 0);
    }
}
