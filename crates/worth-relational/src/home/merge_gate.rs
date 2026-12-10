//! The merge gate. Whether a merge into a branch is governed is decided in
//! one place, [`MergeGovernance::of`], from the branch's protection and
//! sharing; a merge that names an actor is judged by the ReBAC gate
//! whatever the target's governance, and only an actorless merge into an
//! ungoverned branch passes without it.

use std::collections::BTreeSet;

use worth_authz::{
    Audience, BranchAuthorization, BranchOperation, BranchProtection, MergeRequest, RowRef,
};
use worth_id::BranchId;

use super::merging::MergeOptions;
use super::Home;
use crate::commit::DbRoot;
use crate::constraints::Facts;
use crate::git::{BranchRef, Sharing};
use crate::rows::{directory_key, DirectoryRow, RowKey, RowRead, RowSpace, SystemCluster};
use crate::Error;

/// Whether every merge into a branch must pass the merge gate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MergeGovernance {
    /// A private branch under no protection: a merge naming an actor is
    /// still judged, and an actorless (system) merge lands.
    Ungoverned,
    /// A shared branch, or one carrying protection: every merge names an
    /// actor the gate admits.
    Governed,
}

impl MergeGovernance {
    /// The one decision: a branch is ungoverned exactly when it is private
    /// and its protection — its row, else what its sharing stands for — is
    /// open. Sharing is not protection: a branch shared under an open
    /// protection is still governed.
    pub(crate) fn of(protection: BranchProtection, sharing: Sharing) -> Self {
        match (sharing, protection == BranchProtection::open()) {
            (Sharing::Private, true) => Self::Ungoverned,
            (Sharing::Private, false) | (Sharing::Shared(_), _) => Self::Governed,
        }
    }
}

impl Home {
    /// Admits a merge into `target` through the merge gate, reading grants,
    /// relations and both branches' protection through `facts`. Each
    /// touched entity is decided at its partition on the target head and
    /// at its partition on the source, whichever exist.
    pub(super) fn admit_merge<H: RowRead + ?Sized, B: RowRead + ?Sized>(
        &self,
        (target, source): (&BranchRef, &BranchRef),
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
        options: &MergeOptions,
        facts: &Facts<'_, H, B>,
    ) -> Result<(), Error> {
        // The source's protection binds whatever the target admits, actor
        // or not, so a sandbox that forbids merging out never lands.
        let source_protection = facts.protection(source.id, source.sharing.protection());
        if !source_protection
            .decide(BranchOperation::MergeAsSource)
            .is_allowed()
        {
            return Err(worth_authz::Error::MergeAsSourceForbidden { branch: source.id }.into());
        }
        let protection = facts.protection(target.id, target.sharing.protection());
        let actor = match (
            options.actor,
            MergeGovernance::of(protection, target.sharing),
        ) {
            (Some(actor), MergeGovernance::Ungoverned | MergeGovernance::Governed) => actor,
            (None, MergeGovernance::Ungoverned) => return Ok(()),
            (None, MergeGovernance::Governed) => {
                return Err(Error::Schema(
                    "a shared or protected branch merges only with an actor",
                ))
            }
        };
        let mut touched = BTreeSet::new();
        for key in keys {
            // An edge is decided at both its endpoints: one that carries
            // rights (inheritance, a conflict rule, a path hop) changes what
            // both ends disclose, so landing it needs write on both.
            let edge = [SystemCluster::RelationOut, SystemCluster::RelationIn]
                .iter()
                .any(|cluster| cluster.id() == key.cluster());
            let ends = match edge {
                true => vec![key.entity(), key.item()],
                false => vec![key.entity()],
            };
            // Decided at the entity's partition on the target and on the
            // source, so moving it across partitions needs both.
            for (entity, side) in ends
                .into_iter()
                .flat_map(|end| [(end, rows.0), (end, rows.1)])
            {
                if let Some(row) = side.get(&directory_key(entity))? {
                    touched.insert(RowRef::new(entity, DirectoryRow::decode(row.cell())?.scope));
                }
            }
        }
        let touched: Vec<RowRef> = touched.into_iter().collect();
        let mut request = MergeRequest::new(
            Audience::new(actor, target.id, self.now()?),
            source.id,
            &touched,
        )
        .protected_by(protection)
        .source_protected_by(source_protection);
        if let Some(approver) = options.approver {
            request = request.approved_by(approver);
        }
        BranchAuthorization::all_from(self.shared.schema.policy().clone())
            .merge_gate()
            .admit(facts, &request)?;
        Ok(())
    }

    /// Admits a merge that lands no merge commit (up to date, or a
    /// fast-forward) against `root`'s head of `target`, reading the facts
    /// straight from `root`: under the writer lock when `root` is the root
    /// being published over.
    pub(super) fn admit_on_head(
        &self,
        root: &DbRoot,
        (target, source): (BranchId, BranchId),
        (source_rows, keys): (&RowSpace, &BTreeSet<RowKey>),
        options: &MergeOptions,
    ) -> Result<(), Error> {
        let head = &root.head(target)?.snapshot.rows;
        let facts = Facts::new(&root.home_rows, head);
        let admitted = self.admit_merge(
            (root.reference(target)?, root.reference(source)?),
            (head, source_rows),
            keys,
            options,
            &facts,
        );
        facts.settle()?;
        admitted
    }
}
