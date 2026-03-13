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
        /// `None` when sourced from an L2 event (AddedOwner) which doesn't carry threshold.
        /// In that case the current threshold is preserved.
        threshold: Option<u64>,
    },
    RemoveOwner {
        prev_owner: Address,
        owner: Address,
        /// `None` when sourced from an L2 event (RemovedOwner) which doesn't carry threshold.
        threshold: Option<u64>,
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
        /// `None` when the L2 event's additionalInfo could not be decoded.
        /// Falls back to `state.nonce` so that nonce still increments.
        nonce: Option<u64>,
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
                // L2 events (AddedOwner) don't carry threshold → keep current.
                if let Some(t) = threshold {
                    new_state.threshold = t;
                }
            }
            SafeFunction::RemoveOwner { owner, threshold, .. } => {
                if !new_state.owners.contains(&owner) {
                    return Err(SafeProtocolError::OwnerCannotBeRemoved(format!(
                        "Cannot remove owner {owner}. Current owners: {:?}",
                        state.owners
                    )));
                }
                new_state.owners.retain(|o| o != &owner);
                // L2 events (RemovedOwner) don't carry threshold → keep current.
                if let Some(t) = threshold {
                    new_state.threshold = t;
                }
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
                if !new_state.enabled_modules.contains(&module) {
                    new_state.enabled_modules.push(module);
                }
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
                // When nonce is None (additionalInfo decode failed), use current state nonce.
                let actual_nonce = nonce.unwrap_or(state.nonce);
                new_state.nonce = actual_nonce + 1;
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
                threshold: Some(2),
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
                threshold: Some(1),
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
                threshold: Some(1),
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
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(0) }).unwrap();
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
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(0) }).unwrap();
        assert_eq!(s1.nonce, 1);
        let s2 =
            SafeProcessor::apply(&s1, SafeFunction::ExecTransaction { nonce: Some(1) }).unwrap();
        assert_eq!(s2.nonce, 2);
        let s3 =
            SafeProcessor::apply(&s2, SafeFunction::ExecTransaction { nonce: Some(2) }).unwrap();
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
                threshold: Some(2),
            },
        )
        .unwrap();
        assert_eq!(s1.owners[0], owner_3);

        let s2 = SafeProcessor::apply(
            &s1,
            SafeFunction::AddOwnerWithThreshold {
                owner: owner_4,
                threshold: Some(2),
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
    fn enable_module_dedup() {
        // Enabling the same module twice should not create a duplicate.
        let state = test_state();
        let module = address!("7777777777777777777777777777777777777777");

        let s1 = SafeProcessor::apply(&state, SafeFunction::EnableModule { module }).unwrap();
        assert_eq!(s1.enabled_modules.len(), 1);

        // Enable the same module again — should be a no-op.
        let s2 = SafeProcessor::apply(&s1, SafeFunction::EnableModule { module }).unwrap();
        assert_eq!(s2.enabled_modules.len(), 1);
        assert!(s2.enabled_modules.contains(&module));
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

    // ── Ported from Python test_tx_processor_with_factory ────────────────
    // This test mirrors the full lifecycle test in Python, exercising each
    // SafeFunction variant in sequence just as the Python test does.

    #[test]
    fn full_lifecycle_mirroring_python_factory_test() {
        let owner = address!("1111111111111111111111111111111111111111");
        let safe_address = address!("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        let fallback_handler = address!("cccccccccccccccccccccccccccccccccccccccc");
        let master_copy = address!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");

        // 1. setup
        let state = SafeState {
            address: safe_address,
            owners: vec![],
            threshold: 0,
            nonce: 0,
            master_copy: Address::ZERO,
            fallback_handler: Address::ZERO,
            guard: None,

            enabled_modules: vec![],
        };
        let state = SafeProcessor::apply(
            &state,
            SafeFunction::Setup {
                owners: vec![owner],
                threshold: 1,
                fallback_handler,
                master_copy,
            },
        )
        .unwrap();
        assert_eq!(state.enabled_modules, Vec::<Address>::new());
        assert_eq!(state.fallback_handler, fallback_handler);
        assert_eq!(state.master_copy, master_copy);
        assert_eq!(state.owners, vec![owner]);
        assert_eq!(state.threshold, 1);
        assert_eq!(state.nonce, 0);

        // 2. execTransaction + addOwnerWithThreshold
        let new_owner = address!("2222222222222222222222222222222222222222");
        let state =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(0) }).unwrap();
        let state = SafeProcessor::apply(
            &state,
            SafeFunction::AddOwnerWithThreshold {
                owner: new_owner,
                threshold: Some(2),
            },
        )
        .unwrap();
        assert_eq!(state.owners, vec![new_owner, owner]);
        assert_eq!(state.nonce, 1);
        assert_eq!(state.threshold, 2);

        // 3. execTransaction + swapOwner
        let another_owner = address!("3333333333333333333333333333333333333333");
        let state =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(1) }).unwrap();
        let state = SafeProcessor::apply(
            &state,
            SafeFunction::SwapOwner {
                prev_owner: Address::ZERO,
                old_owner: owner,
                new_owner: another_owner,
            },
        )
        .unwrap();
        assert_eq!(state.owners, vec![new_owner, another_owner]);
        assert_eq!(state.nonce, 2);
        assert_eq!(state.threshold, 2);

        // 4. execTransaction + removeOwner
        let state =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(2) }).unwrap();
        let state = SafeProcessor::apply(
            &state,
            SafeFunction::RemoveOwner {
                prev_owner: Address::ZERO,
                owner: another_owner,
                threshold: Some(1),
            },
        )
        .unwrap();
        assert_eq!(state.owners, vec![new_owner]);
        assert_eq!(state.nonce, 3);
        assert_eq!(state.threshold, 1);

        // 5. execTransaction + setFallbackHandler
        let new_fh = address!("dddddddddddddddddddddddddddddddddddddddd");
        let state =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(3) }).unwrap();
        let state =
            SafeProcessor::apply(&state, SafeFunction::SetFallbackHandler { handler: new_fh })
                .unwrap();
        assert_eq!(state.fallback_handler, new_fh);
        assert_eq!(state.nonce, 4);

        // 6. execTransaction + changeMasterCopy
        let new_mc = address!("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee");
        let state =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(4) }).unwrap();
        let state = SafeProcessor::apply(
            &state,
            SafeFunction::ChangeMasterCopy {
                master_copy: new_mc,
            },
        )
        .unwrap();
        assert_eq!(state.master_copy, new_mc);
        assert_eq!(state.nonce, 5);
        assert!(state.enabled_modules.is_empty());

        // 7. execTransaction + enableModule
        let module = address!("7777777777777777777777777777777777777777");
        let state =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(5) }).unwrap();
        let state =
            SafeProcessor::apply(&state, SafeFunction::EnableModule { module }).unwrap();
        assert_eq!(state.enabled_modules, vec![module]);
        assert_eq!(state.nonce, 6);

        // 8. execTransaction + disableModule
        let state =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(6) }).unwrap();
        let state = SafeProcessor::apply(
            &state,
            SafeFunction::DisableModule {
                prev_module: Address::ZERO,
                module,
            },
        )
        .unwrap();
        assert!(state.enabled_modules.is_empty());
        assert_eq!(state.nonce, 7);

        // 9. approveHash - no state change
        let state = SafeProcessor::apply(
            &state,
            SafeFunction::ApproveHash {
                hash: B256::ZERO,
                owner: new_owner,
            },
        )
        .unwrap();
        assert_eq!(state.nonce, 7); // nonce not incrementing for approveHash
    }

    // ── Ported from Python test_process_disable_module_tx ────────────────

    #[test]
    fn disable_module_without_enable_errors() {
        // Python: disabling a module that was never enabled raises ModuleCannotBeDisabled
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

        // Enable then disable should succeed
        let state =
            SafeProcessor::apply(&state, SafeFunction::EnableModule { module }).unwrap();
        assert_eq!(state.enabled_modules, vec![module]);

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

    // ── Ported from Python test_store_new_safe_status (state-level) ─────

    #[test]
    fn nonce_update_preserves_other_fields() {
        // Mirrors Python's test_store_new_safe_status: changing nonce via
        // ExecTransaction should preserve owners, threshold, etc.
        let state = test_state();
        let state =
            SafeProcessor::apply(&state, SafeFunction::ExecTransaction { nonce: Some(0) }).unwrap();
        assert_eq!(state.nonce, 1);
        assert_eq!(state.owners.len(), 2); // unchanged
        assert_eq!(state.threshold, 1); // unchanged
        assert_eq!(
            state.master_copy,
            address!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(
            state.fallback_handler,
            address!("cccccccccccccccccccccccccccccccccccccccc")
        );
    }

    // ── Additional parity: remove owner then re-add ─────────────────────

    #[test]
    fn remove_then_readd_owner() {
        let state = test_state();
        let owner = address!("1111111111111111111111111111111111111111");

        let state = SafeProcessor::apply(
            &state,
            SafeFunction::RemoveOwner {
                prev_owner: Address::ZERO,
                owner,
                threshold: Some(1),
            },
        )
        .unwrap();
        assert_eq!(state.owners.len(), 1);
        assert!(!state.owners.contains(&owner));

        let state = SafeProcessor::apply(
            &state,
            SafeFunction::AddOwnerWithThreshold {
                owner,
                threshold: Some(1),
            },
        )
        .unwrap();
        assert_eq!(state.owners.len(), 2);
        assert_eq!(state.owners[0], owner); // re-added at front
    }
}
