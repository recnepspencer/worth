//! Root pins: which page roots reachability collection must keep.
//!
//! A pin moves `Active -> Expiring -> Expired` and never reaches `Expired`
//! while a reader loan or a child pin is live, so a reader that borrowed a
//! root never loses it to collection (`StoreGCPinSafety`,
//! `LeaseExpiryNoReaderLoss`).

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Lifecycle of one root pin.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum PinLifecycleState {
        Active,
        Expiring,
        Expired,
    }

    /// Why a pin transition refused.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum PinTransitionError {
        DuplicatePinId,
        PinNotFound,
        ParentPinNotActive,
        LeaseNotActive,
        CounterOverflow,
    }

    /// One pin: the root it protects, its optional parent and its live loans.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct PinRecord {
        pub(crate) pin_id: u64,
        pub(crate) root_id: u64,
        pub(crate) parent_pin_id: Option<u64>,
        pub(crate) state: PinLifecycleState,
        pub(crate) active_reader_loans: u64,
        pub(crate) live_child_pins: u64,
    }

    /// The pin table every root pin and reader loan goes through.
    #[derive(Debug, Clone, PartialEq, Eq, Default)]
    pub(crate) struct PinTableKernel {
        pub(super) entries: Vec<PinRecord>,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl PinTableKernel {
        pub(crate) open spec fn spec_len(&self) -> int {
            self.entries@.len() as int
        }

        pub(crate) open spec fn spec_entry_protects(entry: PinRecord, root_id: u64) -> bool {
            entry.root_id == root_id && entry.state != PinLifecycleState::Expired
        }

        pub(crate) open spec fn spec_root_protected(&self, root_id: u64) -> bool {
            exists|i: int| 0 <= i < self.entries@.len()
                && Self::spec_entry_protects(self.entries@[i], root_id)
        }

        pub(crate) open spec fn spec_has_pin_id(&self, pin_id: u64) -> bool {
            exists|i: int| 0 <= i < self.entries@.len() && self.entries@[i].pin_id == pin_id
        }

        pub(crate) open spec fn spec_well_formed(&self) -> bool {
            (forall|i: int, j: int|
                0 <= i < self.entries@.len() && 0 <= j < self.entries@.len() && i != j
                ==> self.entries@[i].pin_id != self.entries@[j].pin_id)
            && (forall|i: int|
                0 <= i < self.entries@.len() && self.entries@[i].state == PinLifecycleState::Expired
                ==> self.entries@[i].active_reader_loans == 0
                    && self.entries@[i].live_child_pins == 0)
        }

        pub(crate) open spec fn spec_entry_at(&self, idx: int) -> PinRecord {
            self.entries@[idx]
        }

        pub(crate) open spec fn spec_entries(&self) -> Seq<PinRecord> {
            self.entries@
        }
    }
}

verus_method! {
    impl PinTableKernel;
    /// An empty pin table.
    pub(crate) fn new() -> (result: Self);
    ensures {
        result.spec_len() == 0,
        result.spec_well_formed(),
    }
    body {
        PinTableKernel { entries: Vec::new() }
    }
}

verus_scan_method! {
    impl PinTableKernel;
    /// The index of the entry for `pin_id`.
    pub(crate) fn find_index(&self, pin_id: u64) -> (result: Option<usize>);
    ensures {
        match result {
            Some(idx) => (idx as int) < self.spec_len()
                && self.spec_entry_at(idx as int).pin_id == pin_id,
            None => !self.spec_has_pin_id(pin_id),
        },
    }
    init {
        let mut i: usize = 0;
    }
    while (i < self.entries.len())
    invariant {
        0 <= i <= self.entries@.len(),
        forall|k: int| 0 <= k < i ==> self.entries@[k].pin_id != pin_id,
    }
    decreases { self.entries@.len() - i, }
    step {
        // `i < len`; a missing entry matches nothing.
        let matches_pin = match self.entries.get(i) {
            Some(entry) => entry.pin_id == pin_id,
            None => false,
        };
        if matches_pin {
            return Some(i);
        }
        i += 1;
    }
    after {
        None
    }
}

verus_scan_method! {
    impl PinTableKernel;
    /// Whether any pin that has not expired protects `root_id`.
    pub(crate) fn is_root_protected(&self, root_id: u64) -> (result: bool);
    ensures {
        result == self.spec_root_protected(root_id),
    }
    init {
        let mut i: usize = 0;
    }
    while (i < self.entries.len())
    invariant {
        0 <= i <= self.entries@.len(),
        forall|k: int| 0 <= k < i ==> !Self::spec_entry_protects(self.entries@[k], root_id),
    }
    decreases { self.entries@.len() - i, }
    step {
        // `i < len`; a missing entry reads as protecting, failing closed.
        let protects = match self.entries.get(i) {
            Some(entry) => entry.root_id == root_id && !matches!(entry.state, PinLifecycleState::Expired),
            None => true,
        };
        if protects {
            return true;
        }
        i += 1;
    }
    after {
        false
    }
}

verus_method! {
    impl PinTableKernel;
    /// Forgets `pin_id` once it has expired; every protected root stays protected.
    pub(crate) fn forget_expired(&mut self, pin_id: u64) -> (result: bool);
    requires {
        old(self).spec_well_formed(),
    }
    ensures {
        final(self).spec_well_formed(),
        forall|r: u64| old(self).spec_root_protected(r) ==> final(self).spec_root_protected(r),
    }
    body {
        let idx = match self.find_index(pin_id) {
            Some(idx) => idx,
            None => return false,
        };
        // `find_index` keeps `idx < len`; a missing entry is not forgotten.
        let expired = match self.entries.get(idx) {
            Some(entry) => matches!(entry.state, PinLifecycleState::Expired),
            None => false,
        };
        if !expired {
            return false;
        }
        self.entries.remove(idx);
        verified! {
            let before = old(self).entries@;
            let at = idx as int;
            assert forall|i: int| 0 <= i < self.entries@.len()
                implies self.entries@[i] == before[if i < at { i } else { i + 1 }] by {};
            assert forall|i: int, j: int|
                0 <= i < self.entries@.len() && 0 <= j < self.entries@.len() && i != j
                implies self.entries@[i].pin_id != self.entries@[j].pin_id by {
                assert(self.entries@[i] == before[if i < at { i } else { i + 1 }]);
                assert(self.entries@[j] == before[if j < at { j } else { j + 1 }]);
            };
            assert forall|i: int|
                0 <= i < self.entries@.len() && self.entries@[i].state == PinLifecycleState::Expired
                implies self.entries@[i].active_reader_loans == 0
                    && self.entries@[i].live_child_pins == 0 by {
                assert(self.entries@[i] == before[if i < at { i } else { i + 1 }]);
            };
            assert forall|r: u64| old(self).spec_root_protected(r)
                implies self.spec_root_protected(r) by {
                let k = choose|k: int| 0 <= k < before.len()
                    && Self::spec_entry_protects(before[k], r);
                assert(k != at);
                let moved = if k < at { k } else { k - 1 };
                assert(self.entries@[moved] == before[k]);
            };
        }
        true
    }
}

#[cfg(not(verus_keep_ghost))]
pub(super) trait VecSetExt<T> {
    fn set(&mut self, index: usize, value: T);
}

#[cfg(not(verus_keep_ghost))]
impl<T> VecSetExt<T> for Vec<T> {
    /// Verus proves every caller's `index < len` (vstd's `Vec::set`
    /// requires it), so the out-of-range case is never reached.
    fn set(&mut self, index: usize, value: T) {
        if let Some(slot) = self.get_mut(index) {
            *slot = value;
        }
    }
}
