//! Atomic reconciliation of a newly certified member set with retained entries.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_relational::facade::identity::EntityId;
use worth_runtime_world::facade::CompositeCommitIdentity;

use super::{
    ManagedDerivedViewState, PreparedMemberBinding, ViewDependency,
    WorthQueryManagedDerivedMemberToken, WorthQueryManagedDerivedValue,
    WorthQueryManagedDerivedViewDenial as Denial,
};
use crate::domain_computation::primary_graph::application_query::derived_view::WorthQueryManagedDerivedViewKey;

pub struct MembershipReconciliationPlan {
    revision: u64,
    commit: CompositeCommitIdentity,
    membership_key: WorthQueryManagedDerivedViewKey,
    tokens: BTreeMap<EntityId, PreparedMemberBinding>,
    members: BTreeSet<EntityId>,
    required: BTreeSet<EntityId>,
}

impl MembershipReconciliationPlan {
    pub fn needs_read(&self, root: EntityId) -> bool {
        self.required.contains(&root)
    }

    pub fn read_count(&self) -> usize {
        self.required.len()
    }

    pub fn retained_count(&self) -> usize {
        self.members.len() - self.required.len()
    }
}

impl<Value> ManagedDerivedViewState<Value>
where
    Value: WorthQueryManagedDerivedValue,
{
    pub(crate) fn plan_membership_reconciliation<Member: WorthQueryManagedDerivedMemberToken>(
        &self,
        membership_key: &WorthQueryManagedDerivedViewKey,
        members: &BTreeMap<EntityId, Member>,
        commit: &CompositeCommitIdentity,
    ) -> Result<MembershipReconciliationPlan, Denial> {
        let retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if retained.disposed {
            return Err(Denial::Disposed);
        }
        if retained.revision_exhausted {
            return Err(Denial::ViewRevisionExhausted);
        }
        if retained.cold {
            return Err(Denial::ColdReconstructionRequired);
        }
        if &retained.current_commit != commit {
            return Err(Denial::StaleSource);
        }
        if retained.membership_key.as_ref() != Some(membership_key) {
            return Err(Denial::ForeignQuery);
        }
        if retained.membership_current() {
            return Err(Denial::MembershipReconciliationRequired);
        }
        if self.limits.rejects_entries(members.len()) {
            return Err(Denial::EntryCapacityExceeded);
        }
        if !retained
            .membership_recipe
            .as_ref()
            .is_some_and(|key| key.has_input_binding())
        {
            return Err(Denial::ColdReconstructionRequired);
        }
        let mut known = BTreeMap::new();
        for (key, entry) in &retained.entries {
            if !entry.recipe.has_input_binding() {
                return Err(Denial::ColdReconstructionRequired);
            }
            if known.insert(key.root(), entry).is_some() {
                return Err(Denial::IncompleteDependencies);
            }
        }
        let required = members
            .iter()
            .filter(|(root, token)| {
                !known.get(root).is_some_and(|entry| {
                    retained.entry_current(entry) && entry.recipe.matches_input(*token)
                })
            })
            .map(|(root, _)| *root)
            .collect();
        let token_bytes = members.values().try_fold(0usize, |bytes, token| {
            bytes
                .checked_add(PreparedMemberBinding::clone_quote(token)?)
                .ok_or(Denial::RetainedBytesExceeded)
        })?;
        if self.limits.rejects_bytes(token_bytes) {
            return Err(Denial::RetainedBytesExceeded);
        }
        let tokens = members
            .iter()
            .map(|(root, token)| Ok((*root, PreparedMemberBinding::clone_admitted(token)?)))
            .collect::<Result<BTreeMap<_, _>, Denial>>()?;
        Ok(MembershipReconciliationPlan {
            revision: retained.revision,
            commit: commit.clone(),
            membership_key: membership_key.clone(),
            members: members.keys().copied().collect(),
            tokens,
            required,
        })
    }

    pub(crate) fn reconcile_membership(
        &self,
        plan: MembershipReconciliationPlan,
        membership: BTreeSet<ViewDependency>,
        entries: Vec<(
            WorthQueryManagedDerivedViewKey,
            Value,
            BTreeSet<ViewDependency>,
        )>,
        commit: &CompositeCommitIdentity,
    ) -> Result<(Vec<WorthQueryManagedDerivedViewKey>, usize), Denial> {
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if retained.disposed {
            return Err(Denial::Disposed);
        }
        if retained.revision_exhausted || retained.revision == u64::MAX {
            retained.revision_exhausted = true;
            retained.cold = true;
            return Err(Denial::ViewRevisionExhausted);
        }
        if retained.cold {
            return Err(Denial::ColdReconstructionRequired);
        }
        if &retained.current_commit != commit
            || plan.commit != *commit
            || retained.revision != plan.revision
        {
            return Err(Denial::StaleSource);
        }
        if retained.membership_current()
            || retained.membership_key.as_ref() != Some(&plan.membership_key)
            || membership.is_empty()
        {
            return Err(Denial::IncompleteDependencies);
        }
        let mut supplied = BTreeSet::new();

        for (key, _, dependencies) in &entries {
            if !plan.required.contains(&key.root())
                || !supplied.insert(key.root())
                || dependencies.is_empty()
            {
                return Err(Denial::IncompleteDependencies);
            }
        }
        if supplied != plan.required {
            return Err(Denial::IncompleteDependencies);
        }
        let removed_members = retained
            .entries
            .keys()
            .filter(|key| !plan.members.contains(&key.root()))
            .count();
        let remaining = retained
            .entries
            .iter()
            .filter(|(key, _)| {
                plan.members.contains(&key.root()) && !plan.required.contains(&key.root())
            })
            .map(|(_, entry)| (entry.recipe.retained_output().as_ref(), &entry.dependencies));
        let incoming = entries
            .iter()
            .map(|(_, value, dependencies)| (value, dependencies));
        let required_bytes = super::image_quote::<WorthQueryManagedDerivedViewKey, Value>(
            remaining.chain(incoming),
            plan.members.len(),
            &membership,
            Some(&plan.tokens),
        )?;
        if self.limits.rejects_bytes(required_bytes) {
            return Err(Denial::RetainedBytesExceeded);
        }
        let mut replacement = retained
            .entries
            .iter()
            .filter(|(key, _)| {
                plan.members.contains(&key.root()) && !plan.required.contains(&key.root())
            })
            .map(|(key, entry)| {
                (
                    key.clone(),
                    (
                        Arc::clone(entry.recipe.retained_output()),
                        entry.dependencies.clone(),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>();
        replacement.extend(
            entries
                .into_iter()
                .map(|(key, value, dependencies)| (key, (Arc::new(value), dependencies))),
        );
        retained.replace_image(
            plan.membership_key,
            Some(plan.tokens),
            membership,
            replacement,
        )?;
        retained.charged_bytes = required_bytes;
        retained.advance_revision();
        Ok((retained.entries.keys().cloned().collect(), removed_members))
    }
}
