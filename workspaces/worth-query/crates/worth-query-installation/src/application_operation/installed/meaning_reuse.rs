//! Reuse, by one installed schema record, of the operation meanings it has
//! already confirmed.
//!
//! `meaning_matches` recompiles an installed operation's contracts from the
//! record's declaration and compares them with the operation's own. Both
//! inputs are immutable: the record's declaration is fixed when the record is
//! built, and an installed operation's backing never changes behind its `Arc`.
//! The answer for one `(record, backing)` pair is therefore fixed. A record
//! remembers, per operation name, the one backing whose meaning it last
//! confirmed; a hit requires that exact `Arc`, and the record holds it, so its
//! address cannot be reused by another backing. Refusals are never remembered,
//! and a rebuilt record starts empty.
use super::backing::InstalledOperationBacking;
use super::WorthQueryInstalledApplicationOperation;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use worth_query_declaration::facade::application_schema::ApplicationSchemaMember;

/// Per schema record; at most one remembered backing per operation name.
#[derive(Default)]
pub(crate) struct ConfirmedOperationMeanings {
    confirmed: Mutex<BTreeMap<String, Arc<InstalledOperationBacking>>>,
}

impl std::fmt::Debug for ConfirmedOperationMeanings {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConfirmedOperationMeanings")
            .finish_non_exhaustive()
    }
}

impl ConfirmedOperationMeanings {
    /// O(log operations), without allocation: whether this record already
    /// confirmed exactly this installed operation's backing.
    pub(crate) fn confirms<Schema, Operation, Input>(
        &self,
        installed: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
    ) -> bool {
        self.confirmed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(installed.core.operation.as_str())
            .is_some_and(|confirmed| Arc::ptr_eq(confirmed, &installed.core))
    }

    /// Replaces the operation name's slot with a newly confirmed backing.
    fn remember(&self, backing: &Arc<InstalledOperationBacking>) {
        let mut confirmed = self
            .confirmed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match confirmed.get_mut(backing.operation.as_str()) {
            Some(slot) => *slot = Arc::clone(backing),
            None => {
                confirmed.insert(backing.operation.clone(), Arc::clone(backing));
            }
        }
    }
}

impl<Schema, Operation, Input> WorthQueryInstalledApplicationOperation<Schema, Operation, Input> {
    /// `meaning_matches` against the record that owns `members` and
    /// `confirmed`; a backing that record already confirmed is not recompiled.
    pub(crate) fn meaning_matches_in(
        &self,
        members: &[ApplicationSchemaMember],
        confirmed: &ConfirmedOperationMeanings,
    ) -> bool {
        if confirmed.confirms(self) {
            return true;
        }
        let matches = self.meaning_matches(members);
        if matches {
            confirmed.remember(&self.core);
        }
        matches
    }
}
