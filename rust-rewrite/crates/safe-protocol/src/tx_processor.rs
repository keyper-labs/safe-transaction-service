use alloy_primitives::{Address, B256};

use crate::errors::SafeProtocolError;

pub const NULL_ADDRESS: Address = Address::ZERO;

#[derive(Debug, Clone)]
pub struct SafeState {
    pub address: Address,
    pub owners: Vec<Address>,
    pub threshold: u64,
    pub nonce: u64,
    pub master_copy: Address,
    pub fallback_handler: Address,
    pub guard: Option<Address>,
    pub enabled_modules: Vec<Address>,
}

#[derive(Debug)]
pub enum SafeFunction {
    Setup {
        owners: Vec<Address>,
        threshold: u64,
        fallback_handler: Address,
        master_copy: Address,
    },
    AddOwnerWithThreshold {
        owner: Address,
        threshold: u64,
    },
    RemoveOwner {
        prev_owner: Address,
        owner: Address,
        threshold: u64,
    },
    SwapOwner {
        prev_owner: Address,
        old_owner: Address,
        new_owner: Address,
    },
    ChangeThreshold {
        threshold: u64,
    },
    ChangeMasterCopy {
        master_copy: Address,
    },
    SetFallbackHandler {
        handler: Address,
    },
    SetGuard {
        guard: Option<Address>, // None = unset (was NULL_ADDRESS)
    },
    EnableModule {
        module: Address,
    },
    DisableModule {
        prev_module: Address,
        module: Address,
    },
    ExecTransaction {
        nonce: u64, // the nonce of the executed tx (state.nonce becomes nonce + 1)
    },
    ApproveHash {
        hash: B256,
        owner: Address,
    },
}

pub struct SafeProcessor;

impl SafeProcessor {
    /// Apply a SafeFunction to the current state, returning the new state.
    /// Mirrors Python's SafeTxProcessor.__process_decoded_transaction logic.
    pub fn apply(state: &SafeState, func: SafeFunction) -> Result<SafeState, SafeProtocolError> {
        let mut new_state = state.clone();

        match func {
            SafeFunction::Setup {
                owners,
                threshold,
                fallback_handler,
                master_copy,
            } => {
                new_state.owners = owners;
                new_state.threshold = threshold;
                new_state.fallback_handler = fallback_handler;
                new_state.master_copy = master_copy;
                new_state.nonce = 0;
                new_state.guard = None;
                new_state.enabled_modules = Vec::new();
            }
            SafeFunction::AddOwnerWithThreshold { owner, threshold } => {
                // Python: safe_last_status.owners.insert(0, owner)
                new_state.owners.insert(0, owner);
                new_state.threshold = threshold;
            }
            SafeFunction::RemoveOwner { owner, threshold, .. } => {
                if !new_state.owners.contains(&owner) {
                    return Err(SafeProtocolError::OwnerCannotBeRemoved(format!(
                        "Cannot remove owner {owner}. Current owners: {:?}",
                        state.owners
                    )));
                }
                new_state.owners.retain(|o| o != &owner);
                new_state.threshold = threshold;
            }
            SafeFunction::SwapOwner {
                old_owner,
                new_owner,
                ..
            } => {
                if !new_state.owners.contains(&old_owner) {
                    return Err(SafeProtocolError::OwnerCannotBeRemoved(format!(
                        "Cannot swap owner {old_owner}, not in owners list"
                    )));
                }
                // Replace in-place preserving position
                for o in &mut new_state.owners {
                    if *o == old_owner {
                        *o = new_owner;
                        break;
                    }
                }
            }
            SafeFunction::ChangeThreshold { threshold } => {
                new_state.threshold = threshold;
            }
            SafeFunction::ChangeMasterCopy { master_copy } => {
                new_state.master_copy = master_copy;
            }
            SafeFunction::SetFallbackHandler { handler } => {
                new_state.fallback_handler = handler;
            }
            SafeFunction::SetGuard { guard } => {
                new_state.guard = guard;
            }
            SafeFunction::EnableModule { module } => {
                new_state.enabled_modules.push(module);
            }
            SafeFunction::DisableModule { module, .. } => {
                if !new_state.enabled_modules.contains(&module) {
                    return Err(SafeProtocolError::ModuleCannotBeDisabled(format!(
                        "Cannot disable module {module}. Current modules: {:?}",
                        state.enabled_modules
                    )));
                }
                new_state.enabled_modules.retain(|m| m != &module);
            }
            SafeFunction::ExecTransaction { nonce } => {
                new_state.nonce = nonce + 1;
            }
            SafeFunction::ApproveHash { .. } => {
                // No state change for SafeState itself
            }
        }

        Ok(new_state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy_primitives::address;

    fn test_state() -> SafeState {
        SafeState {
            address: address!("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            owners: vec![
                address!("1111111111111111111111111111111111111111"),
                address!("2222222222222222222222222222222222222222"),
            ],
            threshold: 1,
            nonce: 0,
            master_copy: address!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
            fallback_handler: address!("cccccccccccccccccccccccccccccccccccccccc"),
            guard: None,
            enabled_modules: vec![],
        }
    }

    #[test]
    fn setup_initializes_state() {
        let state = test_state();
        let new_owners = vec![
            address!("4444444444444444444444444444444444444444"),
            address!("5555555555555555555555555555555555555555"),
            address!("6666666666666666666666666666666666666666"),
        ];
        let new_mc = address!("dddddddddddddddddddddddddddddddddddddddd");
        let new_fh = address!("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee");
        let new = SafeProcessor::apply(
            &state,
            SafeFunction::Setup {
                owners: new_owners.clone(),
                threshold: 2,
                fallback_handler: new_fh,
                master_copy: new_mc,
            },
        )
        .unwrap();
        assert_eq!(new.owners, new_owners);
        assert_eq!(new.threshold, 2);
        assert_eq!(new.nonce, 0);
        assert_eq!(new.master_copy, new_mc);
        assert_eq!(new.fallback_handler, new_fh);
        assert!(new.guard.is_none());
        assert!(new.enabled_modules.is_empty());
    }

    #[test]
    fn add_owner_inserts_at_front() {
        let state = test_state();
        let new_owner = address!("3333333333333333333333333333333333333333");
        let new = SafeProcessor::apply(
            &state,
            SafeFunction::AddOwnerWithThreshold {
                owner: new_owner,
                threshold: 2,
            },
        )
        .unwrap();
        assert_eq!(new.owners[0], new_owner);
        assert_eq!(new.owners.len(), 3);
        assert_eq!(new.threshold, 2);
    }

    #[test]
    fn remove_owner_works() {
        let state = test_state();
        let owner_to_remove = address!("1111111111111111111111111111111111111111");
        let new = SafeProcessor::apply(
            &state,
            SafeFunction::RemoveOwner {
                prev_owner: Address::ZERO,
                owner: owner_to_remove,
                threshold: 1,
            },
        )
        .unwrap();
        assert_eq!(new.owners.len(), 1);
        assert!(!new.owners.contains(&owner_to_remove));
        assert_eq!(new.threshold, 1);
    }

    #[test]
    fn remove_non_existent_owner_errors() {
        let state = test_state();
        let bad = address!("9999999999999999999999999999999999999999");
        let result = SafeProcessor::apply(
            &state,
            SafeFunction::RemoveOwner {
                prev_owner: Address::ZERO,
                owner: bad,
                threshold: 1,
            },
        );
        assert!(matches!(
            result,
            Err(SafeProtocolError::OwnerCannotBeRemoved(_))
        ));
    }

    #[test]
    fn exec_tx_increments_nonce() {
        let state = test_state();
        let new =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: 0 }).unwrap();
        assert_eq!(new.nonce, 1);
    }

    #[test]
    fn enable_then_disable_module() {
        let state = test_state();
        let module = address!("7777777777777777777777777777777777777777");

        let state = SafeProcessor::apply(&state, SafeFunction::EnableModule { module }).unwrap();
        assert_eq!(state.enabled_modules.len(), 1);
        assert_eq!(state.enabled_modules[0], module);

        let state = SafeProcessor::apply(
            &state,
            SafeFunction::DisableModule {
                prev_module: Address::ZERO,
                module,
            },
        )
        .unwrap();
        assert!(state.enabled_modules.is_empty());
    }

    #[test]
    fn disable_non_existent_module_errors() {
        let state = test_state();
        let module = address!("7777777777777777777777777777777777777777");
        let result = SafeProcessor::apply(
            &state,
            SafeFunction::DisableModule {
                prev_module: Address::ZERO,
                module,
            },
        );
        assert!(matches!(
            result,
            Err(SafeProtocolError::ModuleCannotBeDisabled(_))
        ));
    }

    #[test]
    fn swap_owner_preserves_position() {
        let state = test_state();
        let old_owner = address!("1111111111111111111111111111111111111111");
        let new_owner = address!("8888888888888888888888888888888888888888");
        let new = SafeProcessor::apply(
            &state,
            SafeFunction::SwapOwner {
                prev_owner: Address::ZERO,
                old_owner,
                new_owner,
            },
        )
        .unwrap();
        // new_owner should be at position 0 (same as old_owner)
        assert_eq!(new.owners[0], new_owner);
        assert_eq!(new.owners[1], address!("2222222222222222222222222222222222222222"));
        assert_eq!(new.owners.len(), 2);
    }

    #[test]
    fn swap_non_existent_owner_errors() {
        let state = test_state();
        let bad = address!("9999999999999999999999999999999999999999");
        let new_owner = address!("8888888888888888888888888888888888888888");
        let result = SafeProcessor::apply(
            &state,
            SafeFunction::SwapOwner {
                prev_owner: Address::ZERO,
                old_owner: bad,
                new_owner,
            },
        );
        assert!(matches!(
            result,
            Err(SafeProtocolError::OwnerCannotBeRemoved(_))
        ));
    }

    #[test]
    fn change_threshold() {
        let state = test_state();
        let new =
            SafeProcessor::apply(&state, SafeFunction::ChangeThreshold { threshold: 2 }).unwrap();
        assert_eq!(new.threshold, 2);
    }

    #[test]
    fn change_master_copy() {
        let state = test_state();
        let new_mc = address!("dddddddddddddddddddddddddddddddddddddddd");
        let new = SafeProcessor::apply(
            &state,
            SafeFunction::ChangeMasterCopy {
                master_copy: new_mc,
            },
        )
        .unwrap();
        assert_eq!(new.master_copy, new_mc);
    }

    #[test]
    fn set_fallback_handler() {
        let state = test_state();
        let handler = address!("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee");
        let new =
            SafeProcessor::apply(&state, SafeFunction::SetFallbackHandler { handler }).unwrap();
        assert_eq!(new.fallback_handler, handler);
    }

    #[test]
    fn set_and_unset_guard() {
        let state = test_state();
        let guard = address!("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab");
        let new =
            SafeProcessor::apply(&state, SafeFunction::SetGuard { guard: Some(guard) }).unwrap();
        assert_eq!(new.guard, Some(guard));

        let new = SafeProcessor::apply(&new, SafeFunction::SetGuard { guard: None }).unwrap();
        assert_eq!(new.guard, None);
    }

    #[test]
    fn approve_hash_no_state_change() {
        let state = test_state();
        let new = SafeProcessor::apply(
            &state,
            SafeFunction::ApproveHash {
                hash: B256::ZERO,
                owner: state.owners[0],
            },
        )
        .unwrap();
        assert_eq!(new.owners, state.owners);
        assert_eq!(new.threshold, state.threshold);
        assert_eq!(new.nonce, state.nonce);
    }

    #[test]
    fn exec_tx_multiple_nonces() {
        let state = test_state();
        let s1 =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: 0 }).unwrap();
        assert_eq!(s1.nonce, 1);
        let s2 =
            SafeProcessor::apply(&s1, SafeFunction::ExecTransaction { nonce: 1 }).unwrap();
        assert_eq!(s2.nonce, 2);
        let s3 =
            SafeProcessor::apply(&s2, SafeFunction::ExecTransaction { nonce: 2 }).unwrap();
        assert_eq!(s3.nonce, 3);
    }

    #[test]
    fn setup_clears_existing_state() {
        // Simulate a state with modules and guard, then setup should reset everything
        let mut state = test_state();
        state.enabled_modules = vec![
            address!("7777777777777777777777777777777777777777"),
        ];
        state.guard = Some(address!("8888888888888888888888888888888888888888"));
        state.nonce = 42;

        let new = SafeProcessor::apply(
            &state,
            SafeFunction::Setup {
                owners: vec![address!("4444444444444444444444444444444444444444")],
                threshold: 1,
                fallback_handler: Address::ZERO,
                master_copy: address!("dddddddddddddddddddddddddddddddddddddddd"),
            },
        )
        .unwrap();

        assert_eq!(new.nonce, 0);
        assert!(new.enabled_modules.is_empty());
        assert!(new.guard.is_none());
        assert_eq!(new.owners.len(), 1);
    }

    #[test]
    fn add_multiple_owners_ordering() {
        // Python inserts at index 0, so newest owners are at the front
        let state = test_state();
        let owner_3 = address!("3333333333333333333333333333333333333333");
        let owner_4 = address!("4444444444444444444444444444444444444444");

        let s1 = SafeProcessor::apply(
            &state,
            SafeFunction::AddOwnerWithThreshold {
                owner: owner_3,
                threshold: 2,
            },
        )
        .unwrap();
        assert_eq!(s1.owners[0], owner_3);

        let s2 = SafeProcessor::apply(
            &s1,
            SafeFunction::AddOwnerWithThreshold {
                owner: owner_4,
                threshold: 2,
            },
        )
        .unwrap();
        // owner_4 should now be at front
        assert_eq!(s2.owners[0], owner_4);
        assert_eq!(s2.owners[1], owner_3);
        assert_eq!(s2.owners.len(), 4);
    }

    #[test]
    fn swap_owner_in_middle_position() {
        // Test swap of owner that is NOT at position 0
        let state = test_state();
        let old_owner = address!("2222222222222222222222222222222222222222"); // at index 1
        let new_owner = address!("9999999999999999999999999999999999999999");
        let new = SafeProcessor::apply(
            &state,
            SafeFunction::SwapOwner {
                prev_owner: Address::ZERO,
                old_owner,
                new_owner,
            },
        )
        .unwrap();
        // Position 0 should remain unchanged
        assert_eq!(new.owners[0], address!("1111111111111111111111111111111111111111"));
        // Position 1 should have the new owner
        assert_eq!(new.owners[1], new_owner);
        assert_eq!(new.owners.len(), 2);
    }

    #[test]
    fn enable_multiple_modules() {
        let state = test_state();
        let module_1 = address!("7777777777777777777777777777777777777777");
        let module_2 = address!("8888888888888888888888888888888888888888");

        let s1 = SafeProcessor::apply(&state, SafeFunction::EnableModule { module: module_1 })
            .unwrap();
        let s2 =
            SafeProcessor::apply(&s1, SafeFunction::EnableModule { module: module_2 }).unwrap();

        assert_eq!(s2.enabled_modules.len(), 2);
        assert!(s2.enabled_modules.contains(&module_1));
        assert!(s2.enabled_modules.contains(&module_2));
    }

    #[test]
    fn set_guard_with_null_address_none() {
        // In Python, setGuard with NULL_ADDRESS sets guard to None
        let state = test_state();
        let guard = address!("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab");
        let s1 = SafeProcessor::apply(&state, SafeFunction::SetGuard { guard: Some(guard) })
            .unwrap();
        assert_eq!(s1.guard, Some(guard));

        // Unsetting guard with None (Python passes NULL_ADDRESS -> None)
        let s2 =
            SafeProcessor::apply(&s1, SafeFunction::SetGuard { guard: None }).unwrap();
        assert_eq!(s2.guard, None);
    }
}
