//! Manual fields in a three-way merge. Only a branch merge escalates them:
//! a replay (pick, revert, re-applied merge) is its actor's own direct
//! write, and a gesture adoption is the branch's own change. A source
//! change of a manual field escalates against any base, and its resolution
//! needs the ability the field names. A manual field is its own aspect, so
//! escalating it never holds back a sibling field. A field's condition is evaluated only on a row the
//! merging principal may read: on any other row the change escalates
//! without it, so no condition ever turns on a value it may not see.

use std::collections::BTreeSet;

use worth_authz::AbilityId;

use crate::rows::{RowKey, Scope, StoredCell, RESERVED_CLUSTERS};
use crate::schema::Schema;

/// How a merge treats manual fields.
#[derive(Clone, Copy, Debug)]
pub enum ManualMerge<'a> {
    /// Manual fields merge as any other field: a replay or an adoption.
    Off,
    /// A branch merge: every source change of a manual field escalates,
    /// its condition evaluated only on keys outside `blind` (rows the
    /// merging principal may not read).
    Escalate { blind: &'a BTreeSet<RowKey> },
}

impl ManualMerge<'_> {
    pub(crate) fn escalates(&self) -> bool {
        matches!(self, Self::Escalate { .. })
    }
}

/// Every ability resolving the manual escalation of `key`'s source change
/// against any of `bases`, when one escalates.
pub(super) fn manual_escalation(
    schema: &Schema,
    key: &RowKey,
    mode: ManualMerge<'_>,
    (bases, target, source): (
        &[Option<StoredCell>],
        &Option<StoredCell>,
        &Option<StoredCell>,
    ),
) -> Option<BTreeSet<AbilityId>> {
    let ManualMerge::Escalate { blind } = mode else {
        return None;
    };
    if key.scope() != Scope::Branch || key.cluster() >= RESERVED_CLUSTERS {
        return None;
    }
    let decl = schema.aspect(key.aspect()).ok()?;
    let judged = !blind.contains(key);
    let (mut escalated, mut abilities) = (false, BTreeSet::new());
    fn lent(cell: &Option<StoredCell>) -> Option<&[worth_value::Value]> {
        cell.as_ref().and_then(StoredCell::inline)
    }
    let whole = |cell: &Option<StoredCell>| cell.is_none() || lent(cell).is_some();
    for base in bases {
        // Compared as stored. A side holding a spilled field is never read
        // here, so its predicate is not evaluated: its change escalates.
        let field = if base == source || target == source {
            None
        } else if whole(base) && whole(target) && whole(source) {
            decl.escalated((lent(base), lent(target), lent(source)), judged)
        } else {
            decl.escalated((None, None, Some(&[])), false)
        };
        if let Some(field) = field {
            escalated = true;
            abilities.extend(field.resolution_ability());
        }
    }
    escalated.then_some(abilities)
}
