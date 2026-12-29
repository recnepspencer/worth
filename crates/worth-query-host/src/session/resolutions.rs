//! Choices can only be issued for an immutable, disclosed proposal.
//! The original digest includes any choices from an earlier review round.
use crate::{ApprovalProposal, ApprovalSubject, CommitId, Error, HomeId};
use std::marker::PhantomData;
use std::sync::Arc;
use worth_id::BranchMergePair;
use worth_query_decl::WorthProgram;
use worth_relational::{ConflictKind, MergeConflict as RawConflict, Reader, Resolutions, Side};

pub(super) struct Binding {
    pub proposal: ApprovalProposal,
    pub target_head: CommitId,
    pub bases: Vec<CommitId>,
    pub reader: Reader,
    pub home: HomeId,
    pub disputes: Disputes,
    pub prerequisites: Prerequisites,
}

/// Questions answered on the way to a later preview. Saved and resumed
/// reviews expose all their questions directly and have no prerequisites.
/// Sides live only in Resolutions.
#[derive(Default)]
pub(super) struct Prerequisites {
    pub rows: Vec<RawConflict>,
    pub derived: Vec<worth_relational::DerivedDispute>,
}

impl Binding {
    pub fn rows(&self) -> impl Iterator<Item = &RawConflict> {
        self.prerequisites
            .rows
            .iter()
            .chain(self.disputes.conflicts.iter().map(|c| &c.raw))
    }

    pub fn branches(&self) -> Result<(BranchMergePair, CommitId), Error> {
        match self.proposal.subject() {
            ApprovalSubject::BranchSource {
                target,
                source,
                source_head,
                ..
            } => Ok((BranchMergePair { target, source }, source_head)),
            _ => Err(worth_relational::Error::MergePlanChanged.into()),
        }
    }
}

/// A review's choices, including those already sealed in its proposal.
/// Only the issuing review can add or change a choice.
pub struct MergeResolutions<P: WorthProgram> {
    pub(super) binding: Arc<Binding>,
    pub(super) choices: Resolutions,
    program: PhantomData<fn(P) -> P>,
}

impl<P: WorthProgram> MergeResolutions<P> {
    pub(super) fn issued(binding: Arc<Binding>, choices: Resolutions) -> Self {
        Self {
            binding,
            choices,
            program: PhantomData,
        }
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

impl<P: WorthProgram> Clone for MergeResolutions<P> {
    fn clone(&self) -> Self {
        Self::issued(self.binding.clone(), self.choices.clone())
    }
}

impl<P: WorthProgram> std::fmt::Debug for MergeResolutions<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MergeResolutions").finish_non_exhaustive()
    }
}

/// A disclosed edit against deletion of the whole entity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LifecycleConflict {
    pub(super) entity: crate::EntityId,
    pub(super) review: Arc<()>,
}

impl LifecycleConflict {
    pub fn entity(&self) -> crate::EntityId {
        self.entity
    }
}

/// A disclosed conflict, with no public resolution key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeConflict {
    pub(super) review: Arc<()>,
    pub(super) raw: RawConflict,
    pub(super) index: usize,
}

impl MergeConflict {
    pub fn entity(&self) -> crate::EntityId {
        self.raw.entity()
    }
    pub fn kind(&self) -> ConflictKind {
        self.raw.kind()
    }
    pub fn edited_side(&self) -> Option<Side> {
        self.raw.edited_side()
    }
}

use super::attributed::{self, FieldConflict};
use crate::home::Core;

/// The two admitted directions of a declared authored relation.
#[derive(Clone, Debug)]
pub struct DerivedConflict {
    pub(super) review: Arc<()>,
    pub(super) raw: worth_relational::DerivedDispute,
}

impl DerivedConflict {
    pub fn subject(&self) -> crate::EntityId {
        self.raw.subject()
    }

    /// The two choices offered by this dispute. For shared rows, first
    /// and second refer to ascending entity ID, independent of the heads.
    pub fn directions(&self) -> [crate::DerivedChoice; 2] {
        self.raw.directions()
    }

    /// The authored edge, if this direction and relation are offered.
    pub fn alternative<R: worth_query_decl::WorthRelation>(
        &self,
        choice: impl Into<crate::DerivedChoice>,
    ) -> Option<(
        worth_query_decl::EntityRef<R::From>,
        worth_query_decl::EntityRef<R::To>,
    )> {
        let edge = self.raw.alternative(choice.into())?;
        (edge.kind == R::RELATION.kind().get()).then_some((
            worth_query_decl::EntityRef::new(edge.from).ok()?,
            worth_query_decl::EntityRef::new(edge.to).ok()?,
        ))
    }
}

/// One opaque generation, shared by all conflict families.
#[derive(Clone)]
pub(super) struct Disputes {
    pub(super) token: Arc<()>,
    pub derived: Vec<DerivedConflict>,
    pub lifecycle: Vec<LifecycleConflict>,
    pub conflicts: Vec<MergeConflict>,
    pub fields: Vec<FieldConflict>,
}

impl Disputes {
    pub fn issue(
        core: &Core,
        raw: &[RawConflict],
        derived: Vec<worth_relational::DerivedDispute>,
    ) -> Self {
        let token = Arc::new(());
        let mut entities = std::collections::BTreeSet::new();
        let lifecycle = raw
            .iter()
            .filter_map(|c| {
                c.edited_side()?;
                entities.insert(c.entity()).then(|| LifecycleConflict {
                    entity: c.entity(),
                    review: token.clone(),
                })
            })
            .collect();
        Self {
            lifecycle,
            derived: derived
                .into_iter()
                .map(|raw| DerivedConflict {
                    raw,
                    review: token.clone(),
                })
                .collect(),
            fields: attributed::field_conflicts(core, raw, &token),
            conflicts: raw
                .iter()
                .copied()
                .enumerate()
                .map(|(index, raw)| MergeConflict {
                    index,
                    raw,
                    review: token.clone(),
                })
                .collect(),
            token,
        }
    }
    pub fn derived(&self, conflict: &DerivedConflict) -> Result<(), Error> {
        if !Arc::ptr_eq(&self.token, &conflict.review) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        Ok(())
    }
    pub fn field(&self, conflict: &FieldConflict) -> Result<&MergeConflict, Error> {
        if !Arc::ptr_eq(&self.token, &conflict.review) || !self.fields.contains(conflict) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        let raw = self
            .conflicts
            .get(conflict.index)
            .ok_or(worth_relational::Error::MergePlanChanged)?;
        Ok(raw)
    }
    pub fn is_edge(&self, conflict: &MergeConflict) -> bool {
        conflict.kind() != ConflictKind::Law
            && conflict.edited_side().is_none()
            && !self
                .fields
                .iter()
                .any(|field| field.index == conflict.index)
    }

    pub fn edge(&self, conflict: &MergeConflict) -> Result<(), Error> {
        if !Arc::ptr_eq(&self.token, &conflict.review) || !self.is_edge(conflict) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        Ok(())
    }
    pub fn bundle(&self, conflict: &LifecycleConflict) -> Result<Vec<&RawConflict>, Error> {
        if !Arc::ptr_eq(&self.token, &conflict.review) || !self.lifecycle.contains(conflict) {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        let rows: Vec<_> = self
            .conflicts
            .iter()
            .filter(|c| c.entity() == conflict.entity && c.edited_side().is_some())
            .map(|c| &c.raw)
            .collect();
        Ok(rows)
    }
}
