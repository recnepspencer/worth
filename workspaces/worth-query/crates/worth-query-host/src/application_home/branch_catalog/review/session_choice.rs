//! A session's conflicts as a caller holds them, and the sides chosen for them.

use std::marker::PhantomData;

use crate::application_home::HomeReviewId;
use worth_query_execution::facade::branch_merge::{
    WorthQueryConflictSubject, WorthQueryLifecycleResolution, WorthQueryMergeConflict,
    WorthQueryNamingResolutionPosture, WorthQueryRelationResolution, WorthQueryResolutionChoice,
    WorthQueryResolutionKind, WorthQueryResolvedSide,
};

use super::super::BranchDenial;
use super::ReviewHandleHome;

/// Every conflict a session can resolve. Naming choices retain their lineage
/// semantics even when the same records were amended or deleted.
#[derive(Clone, Debug)]
pub enum MergeConflict<Schema> {
    Value(UnresolvedConflict<Schema>),
    Relation(RelationConflict<Schema>),
    Lifecycle(LifecycleConflict<Schema>),
    Naming(UnresolvedConflict<Schema>),
}

impl<Schema> MergeConflict<Schema> {
    pub(super) fn of(conflict: UnresolvedConflict<Schema>) -> Option<Self> {
        Some(match conflict.conflict.resolution_kind()? {
            WorthQueryResolutionKind::Value => Self::Value(conflict),
            WorthQueryResolutionKind::Relation => Self::Relation(RelationConflict(conflict)),
            WorthQueryResolutionKind::Lifecycle => Self::Lifecycle(LifecycleConflict(conflict)),
            WorthQueryResolutionKind::Naming => Self::Naming(conflict),
        })
    }

    pub const fn conflict(&self) -> &WorthQueryMergeConflict {
        self.unresolved().conflict()
    }

    pub const fn index(&self) -> u32 {
        self.unresolved().index()
    }

    const fn unresolved(&self) -> &UnresolvedConflict<Schema> {
        match self {
            Self::Value(conflict) | Self::Naming(conflict) => conflict,
            Self::Relation(RelationConflict(conflict))
            | Self::Lifecycle(LifecycleConflict(conflict)) => conflict,
        }
    }

    fn into_unresolved(self) -> UnresolvedConflict<Schema> {
        match self {
            Self::Value(conflict) | Self::Naming(conflict) => conflict,
            Self::Relation(RelationConflict(conflict))
            | Self::Lifecycle(LifecycleConflict(conflict)) => conflict,
        }
    }

    pub fn take_source(self) -> Result<FieldResolution<Schema>, BranchDenial> {
        self.into_unresolved().take_source()
    }

    pub fn take_target(self) -> Result<FieldResolution<Schema>, BranchDenial> {
        self.into_unresolved().take_target()
    }

    pub fn naming(
        self,
        posture: WorthQueryNamingResolutionPosture,
    ) -> Result<NamingResolution<Schema>, BranchDenial> {
        self.into_unresolved().naming(posture)
    }
}

/// A relation conflict read from one review revision.
#[derive(Clone, Debug)]
pub struct RelationConflict<Schema>(pub(super) UnresolvedConflict<Schema>);

impl<Schema> RelationConflict<Schema> {
    pub const fn conflict(&self) -> &WorthQueryMergeConflict {
        self.0.conflict()
    }

    pub(super) fn choose(
        self,
        choice: WorthQueryRelationResolution,
    ) -> Result<UnresolvedConflict<Schema>, BranchDenial> {
        let typed = WorthQueryResolutionChoice::Relation(choice);
        self.0.check(&typed)?;
        Ok(self.0)
    }
}

/// A modify/delete conflict read from one review revision.
#[derive(Clone, Debug)]
pub struct LifecycleConflict<Schema>(pub(super) UnresolvedConflict<Schema>);

impl<Schema> LifecycleConflict<Schema> {
    pub const fn conflict(&self) -> &WorthQueryMergeConflict {
        self.0.conflict()
    }

    pub(super) fn choose(
        self,
        choice: WorthQueryLifecycleResolution,
    ) -> Result<UnresolvedConflict<Schema>, BranchDenial> {
        let typed = WorthQueryResolutionChoice::Lifecycle(choice);
        self.0.check(&typed)?;
        Ok(self.0)
    }
}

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

    fn check(&self, choice: &WorthQueryResolutionChoice) -> Result<(), BranchDenial> {
        worth_query_execution::facade::branch_merge::WorthQueryMergeResolutions::default()
            .apply_choice(&self.conflict, choice.clone())
            .map_err(|_| BranchDenial::ConflictNotResolvable)
    }

    fn keep(self, side: WorthQueryResolvedSide) -> Result<FieldResolution<Schema>, BranchDenial> {
        self.check(&WorthQueryResolutionChoice::Value(side))?;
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
