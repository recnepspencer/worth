//! What one audience may be told of a commit, decided on both its heads.

use std::borrow::Cow;

use worth_authz::{Ability, Audience, Authorizer, Disclosure};
use worth_id::{BranchId, EntityId};

use super::range::FieldRange;
use super::{CommitNotice, Home};
use crate::Error;
use worth_relational::{CommitNode, DbRoot, Facts, RowChange, RowSpace};

impl Home {
    /// `changes` with the settled rows whose witnesses they move.
    pub(super) fn with_regrounded<'a>(
        &self,
        branch: BranchId,
        (before, after): (&DbRoot, &DbRoot),
        changes: &'a [RowChange],
    ) -> Result<Cow<'a, [RowChange]>, Error> {
        let (Ok(old), Ok(new)) = (before.head(branch), after.head(branch)) else {
            return Ok(Cow::Borrowed(changes));
        };
        let sides = [&old.snapshot.rows, &new.snapshot.rows];
        let regrounded = self.shared.schema.regrounded(changes, sides)?;
        Ok(match regrounded.is_empty() {
            true => Cow::Borrowed(changes),
            false => Cow::Owned(changes.iter().cloned().chain(regrounded).collect()),
        })
    }

    /// What the audience is told of the commit: its head, when it observes
    /// one of `changes` or `told` says it observes the commit otherwise.
    pub(super) fn disclosed_change(
        &self,
        audience: Audience,
        range: Option<FieldRange>,
        roots: (&DbRoot, &DbRoot),
        changes: &[RowChange],
        told: bool,
    ) -> Result<Option<CommitNotice>, Error> {
        self.with_live_disclosures(audience, roots, None, |heads, disclosures| {
            let observed = told || self.observes(range, disclosures, heads, changes)?;
            Ok(observed.then_some(CommitNotice {
                branch: audience.branch(),
                head: heads.1.id,
            }))
        })
    }

    /// Use the same two authority decisions for predicate probes and the
    /// release fence. A failed fact read must invalidate either result.
    pub(super) fn with_live_disclosures<T>(
        &self,
        audience: Audience,
        roots: (&DbRoot, &DbRoot),
        denied: Option<T>,
        read: impl FnOnce(
            (&CommitNode, &CommitNode),
            (&Disclosure<'_>, &Disclosure<'_>),
        ) -> Result<Option<T>, Error>,
    ) -> Result<Option<T>, Error> {
        let (old, new) = match (
            roots.0.head(audience.branch()),
            roots.1.head(audience.branch()),
        ) {
            (Ok(old), Ok(new)) => (old, new),
            (Err(Error::UnknownBranch(_)), _) | (_, Err(Error::UnknownBranch(_))) => {
                return Ok(None)
            }
            (Err(refused), _) | (_, Err(refused)) => return Err(refused),
        };
        let old_facts = Facts::new(&roots.0.home_rows, &old.snapshot.rows);
        let new_facts = Facts::new(&roots.1.home_rows, &new.snapshot.rows);
        let policy = self.shared.schema.policy();
        let observed = (|| {
            let current = Authorizer::new(&new_facts, policy).access(audience)?;
            // Row rights may outlive branch entry. Gate the publication
            // before any destination can receive data or a dirty edge.
            if !current
                .check_branch(Ability::Enter, audience.branch())
                .is_allowed()
            {
                return Ok(denied);
            }
            let before = Disclosure::at_head(Authorizer::new(&old_facts, policy).access(audience)?);
            let after = Disclosure::at_head(current);
            read((&old, &new), (&before, &after))
        })();
        old_facts.settle()?;
        new_facts.settle()?;
        observed
    }
}

pub(super) fn scope_of(
    rows: &RowSpace,
    entity: EntityId,
) -> Result<Option<worth_id::ScopeKey>, Error> {
    Ok(rows.placement(entity)?.map(|found| found.scope))
}
