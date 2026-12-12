//! A merge's review: what merging a source into a branch would land and
//! how ready it is, worked out in memory on one root as one principal may
//! observe it, for a lander the principal names.

use worth_id::{BranchId, EntityId};
use worth_merge::MergePlanDigest;
use worth_query_decl::WorthEntity;
use worth_relational::{MergeConflict, MergeReadiness, Reader, Resolutions};

use super::attributed::{self, FieldConflict, LandedEdge, LandedRow};
use super::changes::{RowChange, RowChanges};
use crate::home::Core;
use crate::Error;

/// What merging a source into the session's branch would do now, as the
/// principal may observe it.
#[derive(Clone, Debug)]
pub struct MergeReview {
    digest: MergePlanDigest,
    conflicts: Vec<MergeConflict>,
    fields: Vec<FieldConflict>,
    fast_forward: bool,
    up_to_date: bool,
    landed: Option<Landed>,
    candidate: Option<worth_relational::MergeCandidate>,
    pub(super) readiness: MergeReadiness,
}

/// What a merge would land, as the principal may observe it.
#[derive(Clone, Debug)]
struct Landed {
    changes: Vec<RowChange>,
    rows: Vec<LandedRow>,
    edges: Vec<LandedEdge>,
}

impl MergeReview {
    /// Pin the settled proposal under the reviewing session's disclosure.
    /// There is no candidate until the visible conflicts are resolved.
    /// A publication or authority change invalidates this speculative pin.
    pub fn candidate<P>(
        &self,
        session: &super::Session<P>,
    ) -> Result<Option<crate::PinnedSnapshot<P>>, Error> {
        let Some(candidate) = &self.candidate else {
            return Ok(None);
        };
        let reader = session.reader();
        let mut fenced = session.core.open_view(session.branch()?, reader, None)?;
        fenced.view = candidate.pin(&fenced.view)?;
        Ok(Some(crate::PinnedSnapshot::from_view(
            &session.core,
            fenced,
            reader,
        )))
    }

    /// The digest sealing the plan: the heads, the bases and every
    /// resolution, plus the settled branch delta for a recomputed graph.
    pub fn digest(&self) -> MergePlanDigest {
        self.digest
    }

    /// The conflicts on rows the principal may see on either side.
    pub fn conflicts(&self) -> &[MergeConflict] {
        &self.conflicts
    }

    /// The conflicts on declared fields, each named by its entity and field;
    /// resolve one with [`ChooseField`](crate::ChooseField).
    pub fn field_conflicts(&self) -> &[FieldConflict] {
        &self.fields
    }

    pub fn fast_forward(&self) -> bool {
        self.fast_forward
    }

    pub fn up_to_date(&self) -> bool {
        self.up_to_date
    }

    /// How ready the merge is under the target's policy for the principal
    /// to land, as it may know it: a gate passes or fails only when it
    /// reads all the gate decides, and is unknown otherwise; each rule
    /// lists the approvals it counts and why it discards every other one.
    pub fn readiness(&self) -> &MergeReadiness {
        &self.readiness
    }

    /// Every row the merge would insert, update or remove on the target,
    /// as the principal may observe it, in entity order; `None` while a
    /// conflict it may see is unresolved. A conflict on rows it may not
    /// see is taken as kept on the target for this answer only, so the
    /// answer never tells whether there is one.
    pub fn landed(&self) -> Option<&[RowChange]> {
        self.landed.as_ref().map(|landed| &landed.changes[..])
    }

    /// The rows of `E` the merge would land, as [`Self::landed`] shows them.
    pub fn landed_of<E: WorthEntity>(&self) -> Option<Vec<RowChange>> {
        let landed = self.landed.as_ref()?;
        Some(
            (landed.changes.iter())
                .filter(|change| change.row == E::ROW_NAME)
                .cloned()
                .collect(),
        )
    }

    /// Each declared field the merge would change, named, with its disclosed
    /// value on the target before, at the source head and merged, in entity
    /// order; `None` exactly when [`Self::landed`] is.
    pub fn landed_values(&self) -> Option<&[LandedRow]> {
        self.landed.as_ref().map(|landed| &landed.rows[..])
    }

    /// Each relation edge (an owner's included) the merge would add or
    /// remove, listed only when the principal may read both of its ends;
    /// `None` exactly when [`Self::landed`] is.
    pub fn landed_edges(&self) -> Option<&[LandedEdge]> {
        self.landed.as_ref().map(|landed| &landed.edges[..])
    }
}

/// The disclosed review of merging `source` into `target`: worked out in
/// memory on one root, landing nothing and forking nothing. The conflicts
/// it names are those on entities the principal may read on either side;
/// every other one is taken as kept on the target for its landing only.
pub(super) fn review(
    core: &Core,
    reader: (Reader, EntityId),
    (target, source): (BranchId, BranchId),
    resolutions: &Resolutions,
) -> Result<MergeReview, Error> {
    // One root for the landing and its readiness: neither moves with a
    // commit landing between them.
    let (landing, readiness) = core
        .rel
        .review_merge((target, source), resolutions, reader)?;
    let preview = landing.preview;
    let landed = match landing.landed {
        None => None,
        Some(landing) => {
            let mut changes = RowChanges::default();
            for row in &landing.rows {
                let shown = (row.before.is_some(), row.after.is_some());
                changes.note_row(core, (row.entity, row.aspect), shown);
            }
            Some(Landed {
                changes: changes.into_changes(),
                rows: attributed::landed_rows(core, landing.rows)?,
                edges: attributed::landed_edges(core, landing.edges),
            })
        }
    };
    Ok(MergeReview {
        digest: preview.digest,
        candidate: landing.candidate,
        fields: attributed::field_conflicts(core, &preview.conflicts),
        conflicts: preview.conflicts,
        fast_forward: preview.fast_forward,
        up_to_date: preview.up_to_date,
        landed,
        readiness,
    })
}
