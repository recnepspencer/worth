//! Atomic reconciliation of a newly certified member set with retained entries.

use std::collections::{BTreeMap, BTreeSet};

use worth_relational::facade::identity::EntityId;
use worth_runtime_world::facade::CompositeCommitIdentity;

use super::storage_quote::{dependency_quote, entry_quote, invalidation_entry_quote};
use super::{
    ManagedDerivedViewState, PreparedMemberBinding, ViewDependency,
    WorthQueryManagedDerivedMemberToken, WorthQueryManagedDerivedValue,
    WorthQueryManagedDerivedViewDenial as Denial,
};
use crate::domain_computation::primary_graph::application_query::derived_view::{
    scope::subscriptions, WorthQueryManagedDerivedViewKey,
};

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
        let required: BTreeSet<_> = members
            .iter()
            .filter(|(root, token)| {
                !known.get(root).is_some_and(|entry| {
                    retained.entry_current(entry) && entry.recipe.matches_input(*token)
                })
            })
            .map(|(root, _)| *root)
            .collect();
        let token_bytes =
            required
                .iter()
                .map(|root| &members[root])
                .try_fold(0usize, |bytes, token| {
                    bytes
                        .checked_add(PreparedMemberBinding::clone_quote(token)?)
                        .ok_or(Denial::RetainedBytesExceeded)
                })?;
        if self.limits.rejects_bytes(token_bytes) {
            return Err(Denial::RetainedBytesExceeded);
        }
        let tokens = required
            .iter()
            .map(|root| {
                Ok((
                    *root,
                    PreparedMemberBinding::clone_admitted(&members[root])?,
                ))
            })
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
        mut plan: MembershipReconciliationPlan,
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
        let membership_bytes = dependency_quote::<WorthQueryManagedDerivedViewKey>(&membership)?;
        let membership_scopes = subscriptions(&membership);
        let recipe = retained
            .recipe
            .as_ref()
            .ok_or(Denial::IncompleteDependencies)?;
        let mut required_bytes = retained
            .charged_bytes
            .checked_sub(retained.membership_bytes)
            .and_then(|bytes| bytes.checked_add(membership_bytes))
            .and_then(|bytes| bytes.checked_add(recipe.scope_interning_growth(&membership_scopes)?))
            .ok_or(Denial::RetainedBytesExceeded)?;
        let invalidation_bytes = invalidation_entry_quote::<WorthQueryManagedDerivedViewKey>();

        let mut removed_members = 0;
        let mut removed = Vec::new();
        for (key, entry) in &retained.entries {
            let left = !plan.members.contains(&key.root());
            if left || plan.required.contains(&key.root()) {
                removed_members += usize::from(left);
                required_bytes = required_bytes
                    .checked_sub(entry.charged_bytes)
                    .and_then(|bytes| bytes.checked_sub(entry.member_bytes))
                    .and_then(|bytes| bytes.checked_sub(invalidation_bytes))
                    .ok_or(Denial::IncompleteDependencies)?;
                removed.push(key.clone());
            }
        }

        let mut inserted = Vec::with_capacity(entries.len());
        for (key, value, dependencies) in entries {
            let charged_bytes =
                entry_quote::<WorthQueryManagedDerivedViewKey, Value>(&value, &dependencies)?;
            let member = plan
                .tokens
                .remove(&key.root())
                .ok_or(Denial::IncompleteDependencies)?;
            let scopes = subscriptions(&dependencies);
            let growth = recipe
                .scope_interning_growth(&scopes)
                .ok_or(Denial::RetainedBytesExceeded)?;
            required_bytes = required_bytes
                .checked_add(charged_bytes)
                .and_then(|bytes| bytes.checked_add(member.charged_bytes))
                .and_then(|bytes| bytes.checked_add(invalidation_bytes))
                .and_then(|bytes| bytes.checked_add(growth))
                .ok_or(Denial::RetainedBytesExceeded)?;
            inserted.push((key, value, scopes, member, charged_bytes));
        }
        if self.limits.rejects_bytes(required_bytes) {
            return Err(Denial::RetainedBytesExceeded);
        }

        if let Err(error) = retained.update_membership(membership_scopes, removed, inserted) {
            // An in-place Signal failure can leave a partial diff. Drop its
            // custody and require cold reconstruction before exposing a value.
            retained.clear_image();
            retained.cold = true;
            retained.advance_revision();
            return Err(error);
        }
        retained.membership_bytes = membership_bytes;
        retained.charged_bytes = required_bytes;
        retained.advance_revision();
        Ok((retained.entries.keys().cloned().collect(), removed_members))
    }
}
