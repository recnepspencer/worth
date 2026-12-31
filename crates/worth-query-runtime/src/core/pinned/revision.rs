//! A field's disclosed history through a pinned snapshot: each
//! first-parent change of the field, newest first, as the snapshot's
//! reader may observe it.

use worth_authz::DisclosedField;
use worth_home::TransactionKind;
use worth_id::{CommitId, EntityId};
use worth_query_decl::lowering::{Disclosed, FieldId, FieldType};
use worth_query_decl::Timestamp;
use worth_relational::{DisclosedCommit, MergeDecision};
use worth_value::Value;

use super::Pinned;
use crate::Error;

/// One disclosed first-parent change, newest first in a history.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldRevision<T> {
    pub commit: CommitId,
    pub kind: TransactionKind,
    /// The disclosed value after the write, absent for a clear.
    pub after: Option<T>,
    pub at: Timestamp,
    pub summary: String,
    pub actor: Option<EntityId>,
    pub replayed_from: Option<CommitId>,
    pub merge_decision: Option<MergeDecision>,
}

impl<T> FieldRevision<T> {
    fn from_account(
        account: DisclosedCommit,
        after: Option<T>,
        merge_decision: Option<MergeDecision>,
    ) -> Self {
        let actor = account.actor.value().and_then(|value| {
            if let Value::Entity(id) = value {
                Some(*id)
            } else {
                None
            }
        });
        Self {
            commit: account.commit,
            kind: account.kind.into(),
            after,
            at: account.at,
            summary: account.summary,
            actor,
            replayed_from: account.replayed_from,
            merge_decision,
        }
    }
}

fn observed<T: FieldType>(field: Option<&DisclosedField>) -> Result<Disclosed<T>, Error> {
    match field {
        None => Ok(Disclosed::Absent),
        Some(DisclosedField::Value(value)) => Ok(Disclosed::Present(T::from_value(value)?)),
        Some(
            DisclosedField::Withheld | DisclosedField::Redacted(_) | DisclosedField::Revealable(_),
        ) => Ok(Disclosed::Withheld),
    }
}

impl Pinned {
    pub fn revisions<T: FieldType>(
        &self,
        entity: EntityId,
        field: FieldId,
        limit: usize,
    ) -> Result<Vec<FieldRevision<T>>, Error> {
        let layout = self.core.lowered.layout(entity.table())?;
        let slot = layout
            .slot(field.index())
            .map_err(|_| Error::unsupported(layout.name(), "a declared field"))?;
        self.read(|view| {
            let mut revisions = Vec::new();
            if limit == 0 || !view.allows_on_branch(worth_query_decl::Ability::Read)? {
                return Ok(revisions);
            }
            let mut at = view.revision(view.commit())?;
            let mut skip = 0;
            while revisions.len() < limit {
                let count = (limit - revisions.len()).saturating_add(skip);
                let commits = at.why_changed(entity, slot.aspect(), count)?;
                let exhausted = commits.len() < count;
                for commit in commits.into_iter().skip(skip) {
                    at = view.revision(commit)?;
                    let Some(account) = at.commit_meta()? else {
                        continue;
                    };
                    let Some((_, fields)) = at.fields(entity, &[slot.aspect()])? else {
                        continue;
                    };
                    let Some(verdict) = fields.into_iter().next() else {
                        continue;
                    };
                    let after = match observed(slot.disclosed(verdict)?.as_ref())? {
                        Disclosed::Present(value) => Some(value),
                        Disclosed::Absent => None,
                        Disclosed::Withheld => continue,
                    };
                    let decision = at.why_merged(entity, slot.aspect())?.map(|m| m.decision);
                    revisions.push(FieldRevision::from_account(account, after, decision));
                }
                if exhausted {
                    break;
                }
                skip = 1;
            }
            Ok(revisions)
        })
    }
}
