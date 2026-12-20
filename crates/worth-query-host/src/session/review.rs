//! A merge's review: what merging a source into a branch would land and
//! how ready it is, worked out in memory on one root as one principal may
//! observe it, for a lander the principal names.

use super::resolutions::{Binding, LifecycleConflict, MergeConflict, MergeResolutions};
use crate::read::{PinnedSnapshot, PreviewSnapshot};
use std::sync::{Arc, Weak};
use worth_authz::{Ability, GrantTarget};
use worth_home::{ApprovalReadiness, ReleaseFence};
use worth_merge::ApprovalDigest;
use worth_query_decl::{WorthEntity, WorthProgram};
use worth_relational::{ConflictKind, MergeConflict as RawConflict, Reader, Resolutions, Side};

use super::attributed::{self, FieldConflict, LandedEdge, LandedRow};
use super::changes::{RowChange, RowChanges};
use crate::home::Core;
use crate::Error;

/// What merging a source into the session's branch would do now, as the
/// principal may observe it.
#[derive(Clone)]
pub struct MergeReview<P: WorthProgram> {
    core: Weak<Core>,
    base: MergeResolutions<P>,
    token: Arc<()>,
    lifecycle: Vec<LifecycleConflict>,
    conflicts: Vec<MergeConflict>,
    fields: Vec<FieldConflict>,
    fast_forward: bool,
    up_to_date: bool,
    landed: Option<Landed>,
    pub(super) readiness: ApprovalReadiness,
}

/// What a merge would land, as the principal may observe it.
#[derive(Clone, Debug)]
struct Landed {
    changes: Vec<RowChange>,
    rows: Vec<LandedRow>,
    edges: Vec<LandedEdge>,
}

impl<P: WorthProgram> std::fmt::Debug for MergeReview<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MergeReview")
            .field("digest", &self.digest())
            .field("conflicts", &self.conflicts)
            .field("readiness", &self.readiness)
            .finish_non_exhaustive()
    }
}

impl<P: WorthProgram> MergeReview<P> {
    /// Begin with the choices already made on this proposal.
    pub fn resolutions(&self) -> MergeResolutions<P> {
        self.base.clone()
    }

    /// Inspect an unpublished, settled candidate and return an owned answer.
    pub fn with_candidate<R>(
        &self,
        resolutions: &MergeResolutions<P>,
        f: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = self.bound(resolutions)?;
        let binding = &self.base.binding;
        let (target, source, _) = binding.branches()?;
        let reader = binding.reader;
        super::merges::require_review(&core, reader, target, source)?;
        core.rel.with_merge_candidate(
            self.proposal(),
            binding.target_head,
            reader,
            &resolutions.choices,
            |preview| {
                let settled = core.preview_view(preview, reader)?;
                let snapshot =
                    PinnedSnapshot::previewed((&core, preview.blobs().clone()), settled, reader);
                let answer = f(&PreviewSnapshot::lend(&snapshot));
                let seen = snapshot.pinned().view()?;
                core.release_after(ReleaseFence::Settled(preview, &[&seen]), None, || answer)
            },
        )
    }

    fn bound(&self, resolutions: &MergeResolutions<P>) -> Result<Arc<Core>, Error> {
        if !Arc::ptr_eq(&self.base.binding, &resolutions.binding) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        self.core
            .upgrade()
            .ok_or_else(|| worth_relational::Error::MergePlanChanged.into())
    }

    /// Resolve one disclosed field on this review's heads as its reader.
    pub fn choose(
        &self,
        resolutions: &mut MergeResolutions<P>,
        conflict: &FieldConflict,
        side: Side,
    ) -> Result<(), Error> {
        if !Arc::ptr_eq(&self.token, &conflict.review) || !self.fields.contains(conflict) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        let raw = self
            .conflicts
            .get(conflict.index)
            .ok_or(worth_relational::Error::MergePlanChanged)?;
        self.admit(resolutions, &[&raw.raw])?;
        resolutions.choices.choose(&raw.raw, side);
        Ok(())
    }

    /// Structural conflicts, including identified edges, placements and names.
    pub fn edge_conflicts(&self) -> impl Iterator<Item = &MergeConflict> {
        self.conflicts.iter().filter(|c| self.is_edge(c))
    }

    fn is_edge(&self, conflict: &MergeConflict) -> bool {
        conflict.kind() != ConflictKind::Law
            && conflict.edited_side().is_none()
            && !self
                .fields
                .iter()
                .any(|field| field.index == conflict.index)
    }

    /// Resolve a structural edge (including a placement or naming edge).
    /// Field, lifecycle and law conflicts cannot use this door.
    pub fn choose_edge(
        &self,
        resolutions: &mut MergeResolutions<P>,
        conflict: &MergeConflict,
        side: Side,
    ) -> Result<(), Error> {
        if !Arc::ptr_eq(&self.token, &conflict.review) || !self.is_edge(conflict) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        self.admit(resolutions, &[&conflict.raw])?;
        resolutions.choices.choose(&conflict.raw, side);
        Ok(())
    }

    pub fn lifecycle_conflicts(&self) -> &[LifecycleConflict] {
        &self.lifecycle
    }

    /// Resolve every disputed authored aspect together. Home's deletion
    /// settlement restores the keeper's bundle, links and names before seal.
    pub fn choose_lifecycle(
        &self,
        resolutions: &mut MergeResolutions<P>,
        conflict: &LifecycleConflict,
        side: Side,
    ) -> Result<(), Error> {
        if !Arc::ptr_eq(&self.token, &conflict.review) || !self.lifecycle.contains(conflict) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        let rows: Vec<_> = self
            .conflicts
            .iter()
            .filter(|c| c.entity() == conflict.entity && c.edited_side().is_some())
            .map(|c| &c.raw)
            .collect();
        self.admit(resolutions, &rows)?;
        for row in rows {
            resolutions.choices.choose(row, side);
        }
        Ok(())
    }

    fn admit(&self, resolutions: &MergeResolutions<P>, rows: &[&RawConflict]) -> Result<(), Error> {
        let core = self.bound(resolutions)?;
        let binding = &self.base.binding;
        let (target, source, source_head) = binding.branches()?;
        let actor = crate::write::writer(binding.reader);
        core.require(target, actor, Ability::Merge)?;
        let into = core.open_view(target, binding.reader, None)?.view;
        let from = core.open_view(source, binding.reader, None)?.view;
        if from.commit() != source_head || into.commit() != binding.target_head {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        core.release_after(ReleaseFence::Views(&[&into, &from]), None, || {
            for row in rows {
                if !worth_relational::ReadView::merge_choice_visible(
                    [&into, &from],
                    &row.row_key(),
                )? {
                    return Err(worth_relational::Error::MergePlanChanged.into());
                }
                if row.kind() == ConflictKind::Manual {
                    self.require_resolver(&core, target, row)?;
                }
            }
            Ok(())
        })
    }

    fn require_resolver(
        &self,
        core: &Core,
        target: crate::BranchId,
        row: &RawConflict,
    ) -> Result<(), Error> {
        let entity = row.entity();
        let layout = core.lowered.layout(entity.table())?;
        let Some(id) = layout
            .field_of(row.aspect())
            .and_then(|i| layout.fields.get(i))
            .and_then(|field| field.shape().resolution_ability())
        else {
            return Ok(());
        };
        let ability = Ability::Custom(id);
        let actor = crate::write::writer(self.base.binding.reader);
        if !core.may(
            (target, actor),
            (ability, GrantTarget::Entity(entity)),
            true,
        )? {
            return Err(worth_authz::Error::RowsOutOfReach {
                ability,
                branch: target,
                unreachable: 1,
            }
            .into());
        }
        Ok(())
    }

    /// The digest sealing the plan: the heads, the bases and every
    /// resolution.
    pub fn digest(&self) -> ApprovalDigest {
        self.proposal().digest()
    }

    pub fn proposal(&self) -> &crate::ApprovalProposal {
        &self.base.binding.proposal
    }

    /// The conflicts on rows the principal may see on either side.
    pub fn conflicts(&self) -> &[MergeConflict] {
        &self.conflicts
    }

    /// The conflicts on declared fields, each named by its entity and field;
    /// resolve one with [`Self::choose`].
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
    pub fn readiness(&self) -> &ApprovalReadiness {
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
pub(super) fn review<P: WorthProgram>(
    core: &Arc<Core>,
    reader: Reader,
    choices: &Resolutions,
    (landing, readiness): (worth_home::MergeLanding, ApprovalReadiness),
) -> Result<MergeReview<P>, Error> {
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
                changes: changes.landed(&landing.owners),
                rows: attributed::landed_rows(core, landing.rows)?,
                edges: attributed::landed_edges(core, landing.edges),
            })
        }
    };
    let token = Arc::new(());
    let mut entities = std::collections::BTreeSet::new();
    let lifecycle = preview
        .conflicts
        .iter()
        .filter_map(|c| {
            c.edited_side()?;
            entities.insert(c.entity()).then(|| LifecycleConflict {
                entity: c.entity(),
                review: token.clone(),
            })
        })
        .collect();
    Ok(MergeReview {
        core: Arc::downgrade(core),
        base: MergeResolutions::issued(
            Arc::new(Binding {
                proposal: preview.proposal,
                reader,
                target_head: landing.target_head,
                home: core.rel.home_id(),
            }),
            choices.clone(),
        ),
        lifecycle,
        fields: attributed::field_conflicts(core, &preview.conflicts, &token),
        conflicts: preview
            .conflicts
            .into_iter()
            .enumerate()
            .map(|(index, raw)| MergeConflict {
                index,
                raw,
                review: token.clone(),
            })
            .collect(),
        token,
        fast_forward: preview.fast_forward,
        up_to_date: preview.up_to_date,
        landed,
        readiness,
    })
}
