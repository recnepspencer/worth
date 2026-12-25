//! A merge's review: what merging a source into a branch would land and
//! how ready it is, worked out in memory on one root as one principal may
//! observe it, for a lander the principal names.

use super::resolutions::{Binding, Disputes, LifecycleConflict, MergeConflict, MergeResolutions};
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
    disputes: Disputes,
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
            .field("conflicts", &self.disputes.conflicts)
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
                snapshot.release_preview(preview, None, answer)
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
        let raw = self.disputes.field(conflict)?;
        self.admit(resolutions, &[&raw.raw])?;
        resolutions.choices.choose(&raw.raw, side);
        Ok(())
    }

    /// Structural conflicts, including identified edges, placements and names.
    pub fn edge_conflicts(&self) -> impl Iterator<Item = &MergeConflict> {
        self.conflicts().iter().filter(|c| self.disputes.is_edge(c))
    }

    /// Resolve a structural edge (including a placement or naming edge).
    /// Field, lifecycle and law conflicts cannot use this door.
    pub fn choose_edge(
        &self,
        resolutions: &mut MergeResolutions<P>,
        conflict: &MergeConflict,
        side: Side,
    ) -> Result<(), Error> {
        self.disputes.edge(conflict)?;
        self.admit(resolutions, &[&conflict.raw])?;
        resolutions.choices.choose(&conflict.raw, side);
        Ok(())
    }

    pub fn lifecycle_conflicts(&self) -> &[LifecycleConflict] {
        &self.disputes.lifecycle
    }

    /// Resolve every disputed authored aspect together. Home's deletion
    /// settlement restores the keeper's bundle, links and names before seal.
    pub fn choose_lifecycle(
        &self,
        resolutions: &mut MergeResolutions<P>,
        conflict: &LifecycleConflict,
        side: Side,
    ) -> Result<(), Error> {
        let rows = self.disputes.bundle(conflict)?;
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
                    &[&into, &from],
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

    /// Binds the heads, bases and every resolution.
    pub fn digest(&self) -> ApprovalDigest {
        self.proposal().digest()
    }

    pub fn proposal(&self) -> &crate::ApprovalProposal {
        &self.base.binding.proposal
    }

    /// The conflicts on rows the principal may see on either side.
    pub fn conflicts(&self) -> &[MergeConflict] {
        &self.disputes.conflicts
    }

    /// The conflicts on declared fields, each named by its entity and field;
    /// resolve one with [`Self::choose`].
    pub fn field_conflicts(&self) -> &[FieldConflict] {
        &self.disputes.fields
    }

    pub fn fast_forward(&self) -> bool {
        self.fast_forward
    }

    pub fn up_to_date(&self) -> bool {
        self.up_to_date
    }

    /// Disclosed approval counts, discards and gates. A gate is unknown
    /// unless the principal reads everything it decides.
    pub fn readiness(&self) -> &ApprovalReadiness {
        &self.readiness
    }

    /// Visible edits in entity order, or `None` for an unresolved visible
    /// dispute. Hidden conflicts keep target for this projection only.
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

    /// Changed fields in entity order with target, source and merged values.
    pub fn landed_values(&self) -> Option<&[LandedRow]> {
        self.landed.as_ref().map(|landed| &landed.rows[..])
    }

    /// Changed relations whose endpoints the principal can both read.
    pub fn landed_edges(&self) -> Option<&[LandedEdge]> {
        self.landed.as_ref().map(|landed| &landed.edges[..])
    }
}

/// Attribute disclosed conflicts and edits without forking.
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
        disputes: Disputes::issue(core, &preview.conflicts),
        fast_forward: preview.fast_forward,
        up_to_date: preview.up_to_date,
        landed,
        readiness,
    })
}
