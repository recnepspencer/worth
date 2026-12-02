//! A session's conflicts as a caller holds them, and the sides chosen for them.

use std::marker::PhantomData;

use worth_query_execution::facade::branch_merge::{
    WorthQueryConflictSubject, WorthQueryMergeConflict, WorthQueryNamingResolutionPosture,
    WorthQueryResolvedSide,
};
use worth_store_application::HomeReviewId;

use super::super::BranchDenial;
use super::ReviewHandleHome;

/// One conflict of a session, owned, so the session stays free to resolve it.
/// It is bound to the session revision it was read at.
#[derive(Clone, Debug)]
pub struct UnresolvedConflict<Schema> {
    pub(super) review: HomeReviewId,
    pub(super) revision: u64,
    pub(super) home: ReviewHandleHome,
    pub(super) index: u32,
    pub(super) conflict: WorthQueryMergeConflict,
    pub(super) schema: PhantomData<fn() -> Schema>,
}

impl<Schema> UnresolvedConflict<Schema> {
    /// Its index in the session's unresolved draft.
    pub const fn index(&self) -> u32 {
        self.index
    }

    pub const fn conflict(&self) -> &WorthQueryMergeConflict {
        &self.conflict
    }

    /// Keep the source's side of the field. Only a field takes a side.
    pub fn take_source(self) -> Result<FieldResolution<Schema>, BranchDenial> {
        self.keep(WorthQueryResolvedSide::Source)
    }

    /// Keep the target's side of the field. Only a field takes a side.
    pub fn take_target(self) -> Result<FieldResolution<Schema>, BranchDenial> {
        self.keep(WorthQueryResolvedSide::Target)
    }

    /// Choose which lineage an occurrence keeps.
    pub fn naming(
        self,
        posture: WorthQueryNamingResolutionPosture,
    ) -> Result<NamingResolution<Schema>, BranchDenial> {
        if !matches!(
            self.conflict.subject(),
            WorthQueryConflictSubject::Naming { .. }
        ) {
            return Err(BranchDenial::ConflictNotResolvable);
        }
        Ok(NamingResolution {
            review: self.review,
            revision: self.revision,
            home: self.home,
            index: self.index,
            posture,
            schema: PhantomData,
        })
    }

    fn keep(self, side: WorthQueryResolvedSide) -> Result<FieldResolution<Schema>, BranchDenial> {
        let resolvable = match self.conflict.subject() {
            WorthQueryConflictSubject::Field { entity, .. } => entity.identity().is_some(),
            WorthQueryConflictSubject::RelationField { relation, .. } => relation.is_some(),
            _ => false,
        };
        if !resolvable {
            return Err(BranchDenial::ConflictNotResolvable);
        }
        Ok(FieldResolution {
            review: self.review,
            revision: self.revision,
            home: self.home,
            index: self.index,
            side,
            schema: PhantomData,
        })
    }
}

/// The side chosen for one field conflict, bound to the revision it was read at.
#[derive(Clone, Debug)]
pub struct FieldResolution<Schema> {
    pub(super) review: HomeReviewId,
    pub(super) revision: u64,
    pub(super) home: ReviewHandleHome,
    pub(super) index: u32,
    pub(super) side: WorthQueryResolvedSide,
    pub(super) schema: PhantomData<fn() -> Schema>,
}

/// An occurrence's selected lineage, bound to its unresolved draft revision.
#[derive(Clone, Debug)]
pub struct NamingResolution<Schema> {
    pub(super) review: HomeReviewId,
    pub(super) revision: u64,
    pub(super) home: ReviewHandleHome,
    pub(super) index: u32,
    pub(super) posture: WorthQueryNamingResolutionPosture,
    pub(super) schema: PhantomData<fn() -> Schema>,
}
