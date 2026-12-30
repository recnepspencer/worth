//! A merge's review: what merging a source into a branch would land and how ready it is, worked
//! out in memory on one root as one principal may observe it, for a lander the principal names.

mod carry;
pub use carry::Reopened;

use super::{
    attributed::{self, FieldConflict, LandedEdge, LandedRow},
    changes::{RowChange, RowChanges},
    resolutions::{
        Binding, DerivedConflict, Disputes, LifecycleConflict, MergeConflict, Prerequisites,
    },
};
use crate::{
    home::Core,
    read::{PinnedSnapshot, PreviewSnapshot},
    Error,
};
use std::sync::{Arc, Weak};
use worth_authz::Ability;
use worth_home::{ApprovalReadiness, ReleaseFence};
use worth_id::{BranchMergePair, CommitId, HomeId};
use worth_merge::ApprovalDigest;
use worth_query_decl::{WorthEntity, WorthProgram};
use worth_relational::{MergeConflict as RawConflict, ReadView, Reader, Resolutions, Side};

/// What merging a source into the session's branch would do now, as the
/// principal may observe it.
pub struct MergeReview<P: WorthProgram> {
    core: Weak<Core>,
    pub(super) binding: Arc<Binding>,
    pub(super) choices: Resolutions,
    program: std::marker::PhantomData<fn(P) -> P>,
    fast_forward: bool,
    up_to_date: bool,
    landed: Option<Arc<Landed>>,
    pub(super) readiness: ApprovalReadiness,
}

// Alternative decisions can be explored independently on one immutable
// disclosure. Only a whole review can be copied or submitted.
impl<P: WorthProgram> Clone for MergeReview<P> {
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            binding: self.binding.clone(),
            choices: self.choices.clone(),
            program: std::marker::PhantomData,
            fast_forward: self.fast_forward,
            up_to_date: self.up_to_date,
            landed: self.landed.clone(),
            readiness: self.readiness.clone(),
        }
    }
}

impl<P: WorthProgram> MergeReview<P> {
    /// Source of this ordered merge, including for an intake publication.
    pub fn source(&self) -> Result<crate::BranchId, Error> {
        Ok(self.binding.branches()?.0.source)
    }

    pub(super) fn heads(&self) -> Result<(CommitId, CommitId), Error> {
        Ok((self.binding.target_head, self.binding.branches()?.1))
    }

    pub(super) fn prerequisites(&self) -> Prerequisites {
        let b = &self.binding;
        Prerequisites {
            rows: b
                .rows()
                .filter(|row| self.choices.choice(&row.row_key()).is_some())
                .copied()
                .collect(),
            derived: b
                .prerequisites
                .derived
                .iter()
                .chain(b.disputes.derived.iter().map(|d| &d.raw))
                .filter(|d| self.choices.derived_choice(d).is_some())
                .copied()
                .collect(),
        }
    }

    pub(super) fn check(
        &self,
        home: HomeId,
        reader: Reader,
        pair: BranchMergePair,
    ) -> Result<(CommitId, CommitId), Error> {
        let (bound, from) = self.binding.branches()?;
        if self.binding.home != home || self.binding.reader != reader || pair != bound {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        Ok((self.binding.target_head, from))
    }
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
            .field("derived", &self.disputes().derived)
            .field("conflicts", &self.disputes().conflicts)
            .field("readiness", &self.readiness)
            .finish_non_exhaustive()
    }
}

impl<P: WorthProgram> MergeReview<P> {
    fn disputes(&self) -> &Disputes {
        &self.binding.disputes
    }

    /// Inspect an unpublished, settled candidate and return an owned answer.
    pub fn with_candidate<R>(
        &self,
        f: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = self.core()?;
        let binding = &self.binding;
        let (BranchMergePair { target, source }, _) = binding.branches()?;
        let reader = binding.reader;
        super::merges::require_review(&core, reader, target, source)?;
        core.rel.with_merge_candidate(
            self.proposal(),
            binding.target_head,
            reader,
            &self.choices,
            &core.review_work(),
            |preview| PinnedSnapshot::inspect_preview(&core, preview, reader, f),
        )
    }
    pub(super) fn core(&self) -> Result<Arc<Core>, Error> {
        self.core
            .upgrade()
            .ok_or_else(|| worth_relational::Error::MergePlanChanged.into())
    }
    /// Resolve one disclosed field on this review's heads as its reader.
    pub fn choose(&mut self, conflict: &FieldConflict, side: Side) -> Result<(), Error> {
        let raw = self.disputes().field(conflict)?.raw;
        self.admit(&[&raw], None)?;
        self.choices.choose(&raw, side);
        Ok(())
    }
    /// The recorded side, even when both alternatives have the same value.
    pub fn chosen(&self, conflict: &FieldConflict) -> Result<Option<Side>, Error> {
        let raw = self.disputes().field(conflict)?;
        self.chosen_rows(&[&raw.raw])
    }
    /// Structural conflicts, including identified edges, placements and names.
    pub fn edge_conflicts(&self) -> impl Iterator<Item = &MergeConflict> {
        self.conflicts()
            .iter()
            .filter(|c| self.disputes().is_edge(c))
    }
    /// Resolve a structural edge (including a placement or naming edge).
    /// Field, lifecycle and law conflicts cannot use this door.
    pub fn choose_edge(&mut self, conflict: &MergeConflict, side: Side) -> Result<(), Error> {
        self.disputes().edge(conflict)?;
        self.admit(&[&conflict.raw], None)?;
        self.choices.choose(&conflict.raw, side);
        Ok(())
    }
    /// The recorded side of a disclosed structural conflict.
    pub fn chosen_edge(&self, conflict: &MergeConflict) -> Result<Option<Side>, Error> {
        self.disputes().edge(conflict)?;
        self.chosen_rows(&[&conflict.raw])
    }
    pub fn lifecycle_conflicts(&self) -> &[LifecycleConflict] {
        &self.disputes().lifecycle
    }
    /// Resolve every disputed authored aspect together. Home's deletion
    /// settlement restores the keeper's bundle, links and names before seal.
    pub fn choose_lifecycle(
        &mut self,
        conflict: &LifecycleConflict,
        side: Side,
    ) -> Result<(), Error> {
        let rows = self.binding.disputes.bundle(conflict)?;
        self.admit(&rows, None)?;
        for row in rows {
            self.choices.choose(row, side);
        }
        Ok(())
    }
    /// A lifecycle decision exists only for the entire bundle.
    pub fn chosen_lifecycle(&self, conflict: &LifecycleConflict) -> Result<Option<Side>, Error> {
        self.chosen_rows(&self.disputes().bundle(conflict)?)
    }
    /// Producer decisions visible on both contributing heads.
    /// The undecided candidate remains inspectable with [`Self::with_candidate`].
    pub fn derived_conflicts(&self) -> &[DerivedConflict] {
        &self.disputes().derived
    }
    /// Select one declared authored edge from this review.
    pub fn choose_derived(
        &mut self,
        conflict: &DerivedConflict,
        choice: impl Into<crate::DerivedChoice>,
    ) -> Result<(), Error> {
        self.disputes().derived(conflict)?;
        self.admit(&[], Some(conflict))?;
        self.choices.choose_derived(conflict.raw, choice.into())?;
        Ok(())
    }
    /// The recorded direction of this producer dispute.
    pub fn chosen_derived(
        &self,
        conflict: &DerivedConflict,
    ) -> Result<Option<crate::DerivedChoice>, Error> {
        self.disputes().derived(conflict)?;
        self.with_views(None, |views, _| {
            Ok(if conflict.raw.visible(&views)? {
                self.choices.derived_choice(&conflict.raw)
            } else {
                None
            })
        })
    }

    fn chosen_rows(&self, rows: &[&RawConflict]) -> Result<Option<Side>, Error> {
        self.with_views(None, |views, _| {
            if !visible(&views, rows)? {
                return Ok(None);
            }
            Ok(decision(&self.choices, rows))
        })
    }

    fn admit(&self, rows: &[&RawConflict], derived: Option<&DerivedConflict>) -> Result<(), Error> {
        self.with_views(None, |[into, from], _| {
            into.require_on_branch(Ability::Merge)?;
            Ok(into.admit_merge_choices(from, rows, derived.map(|d| &d.raw))?)
        })
    }

    fn with_views<T>(
        &self,
        earlier_source: Option<worth_id::BranchId>,
        read: impl FnOnce([&ReadView; 2], Option<&ReadView>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let core = self.core()?;
        let binding = &self.binding;
        let (BranchMergePair { target, source }, source_head) = binding.branches()?;
        let into = core.open_view(target, binding.reader, None)?.view;
        let from = into.answer_on(source)?;
        if from.commit() != source_head || into.commit() != binding.target_head {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        let views = [&into, &from];
        // A fork decision also depends on current access to the original
        // source. Judge all contributing branches at one release boundary.
        let earlier = match earlier_source {
            Some(branch) => {
                crate::Unknown::Branch.absent(into.answer_on(branch).map_err(Error::from))?
            }
            None => None,
        };
        let fence: &[&ReadView] = match &earlier {
            Some(view) => &[&into, &from, view],
            None => &views,
        };
        core.release_after(ReleaseFence::Views(fence), None, || {
            from.require_on_branch(Ability::Enter)?;
            if !into.allows_on_branch(Ability::Merge)? {
                into.require_on_branch(Ability::Approve)?;
            }
            read(views, earlier.as_ref())
        })
    }
    /// Digest of the last preview. Refresh after choosing to seal new answers.
    pub fn digest(&self) -> ApprovalDigest {
        self.proposal().digest()
    }
    /// The last preview, including answers already sealed at that round.
    pub fn proposal(&self) -> &crate::ApprovalProposal {
        &self.binding.proposal
    }
    /// The conflicts on rows the principal may see on either side.
    pub fn conflicts(&self) -> &[MergeConflict] {
        &self.disputes().conflicts
    }
    /// The conflicts on declared fields, each named by its entity and field;
    /// resolve one with [`Self::choose`].
    pub fn field_conflicts(&self) -> &[FieldConflict] {
        &self.disputes().fields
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
    prerequisites: super::resolutions::Prerequisites,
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
        binding: Arc::new(Binding {
            proposal: preview.proposal,
            reader,
            target_head: landing.target_head,
            bases: landing.bases,
            home: core.rel.home_id(),
            disputes: Disputes::issue(core, &preview.conflicts, preview.derived),
            prerequisites,
        }),
        choices: choices.clone(),
        program: std::marker::PhantomData,
        fast_forward: preview.fast_forward,
        up_to_date: preview.up_to_date,
        landed: landed.map(Arc::new),
        readiness,
    })
}

fn visible(views: &[&ReadView; 2], rows: &[&RawConflict]) -> Result<bool, Error> {
    // Match admission and the saved draft: every disputed key must
    // still be disclosed, including each manual aspect of a bundle.
    for row in rows {
        if !ReadView::merge_choice_visible(views, &row.row_key())? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn decision(choices: &Resolutions, rows: &[&RawConflict]) -> Option<Side> {
    let side = choices.choice(&rows.first()?.row_key())?;
    rows.iter()
        .all(|row| choices.choice(&row.row_key()) == Some(side))
        .then_some(side)
}
