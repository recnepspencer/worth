//! Which side a merge keeps of a field it could not decide.
use std::collections::BTreeMap;

use worth_foundational::facade::AspectFieldLocator;
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::lineage::PersistentNameKey;

use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
};
use super::resolution_choice::{
    WorthQueryLifecycleResolution, WorthQueryRelationResolution, WorthQueryResolutionChoice,
};

/// The side a resolution keeps.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum WorthQueryResolvedSide {
    Target,
    Source,
}

impl WorthQueryResolvedSide {
    /// The recorded form of the choice.
    pub const fn code(self) -> u8 {
        match self {
            Self::Target => 0,
            Self::Source => 1,
        }
    }

    pub const fn of_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Target),
            1 => Some(Self::Source),
            _ => None,
        }
    }
}

/// Selects which canonical lineage is retained for a contested occurrence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryNamingResolutionPosture {
    KeepTargetLineage,
    KeepSourceLineage,
}

impl WorthQueryNamingResolutionPosture {
    pub const fn side(self) -> WorthQueryResolvedSide {
        match self {
            Self::KeepTargetLineage => WorthQueryResolvedSide::Target,
            Self::KeepSourceLineage => WorthQueryResolvedSide::Source,
        }
    }

    pub const fn from_side(side: WorthQueryResolvedSide) -> Self {
        match side {
            WorthQueryResolvedSide::Target => Self::KeepTargetLineage,
            WorthQueryResolvedSide::Source => Self::KeepSourceLineage,
        }
    }
}

/// The choices a conflict can take, once its disclosed subject is known.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryResolutionKind {
    Value,
    Relation,
    Lifecycle,
    Naming,
}

impl WorthQueryMergeConflict {
    pub fn resolution_kind(&self) -> Option<WorthQueryResolutionKind> {
        use WorthQueryResolutionKind as Resolution;
        match self.subject() {
            Subject::Field { entity, .. } => (entity.identity().is_some()
                && matches!(self.kind(), Kind::BothModified | Kind::CreateCreateIdentity))
            .then_some(Resolution::Value),
            Subject::RelationField { relation, .. } => (relation.is_some()
                && self.kind() == Kind::ValueConflict)
                .then_some(Resolution::Relation),
            Subject::Relation { relation, .. } => (relation.is_some()
                && matches!(
                    self.kind(),
                    Kind::BothModified
                        | Kind::ModifyDelete
                        | Kind::DeleteModify
                        | Kind::ConcurrentAddRemove
                ))
            .then_some(Resolution::Relation),
            Subject::EntityLifecycle { entity } => (entity.identity().is_some()
                && matches!(self.kind(), Kind::ModifyDelete | Kind::DeleteModify))
            .then_some(Resolution::Lifecycle),
            Subject::Naming { .. } => Some(Resolution::Naming),
            Subject::Invariant { .. }
            | Subject::Workflow { .. }
            | Subject::WorkflowEvidence { .. }
            | Subject::Capability { .. } => None,
        }
    }
}

/// A choice that does not apply to a conflict.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryUnresolvableConflict;

/// Choices indexed by the records and fields they govern.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorthQueryMergeResolutions {
    fields: BTreeMap<(EntityId, AspectFieldLocator), WorthQueryResolvedSide>,
    payloads: BTreeMap<(RelationId, AspectFieldLocator), WorthQueryRelationResolution>,
    relations: BTreeMap<RelationId, WorthQueryResolvedSide>,
    lifecycle: BTreeMap<EntityId, WorthQueryLifecycleResolution>,
    names: BTreeMap<PersistentNameKey, WorthQueryNamingResolutionPosture>,
}

impl WorthQueryMergeResolutions {
    pub(super) const NONE: Self = Self {
        fields: BTreeMap::new(),
        payloads: BTreeMap::new(),
        relations: BTreeMap::new(),
        lifecycle: BTreeMap::new(),
        names: BTreeMap::new(),
    };

    pub fn apply_choice(
        &mut self,
        conflict: &WorthQueryMergeConflict,
        choice: WorthQueryResolutionChoice,
    ) -> Result<(), WorthQueryUnresolvableConflict> {
        use WorthQueryResolutionChoice as Choice;
        use WorthQueryResolutionKind as Kind;
        let refusal = WorthQueryUnresolvableConflict;
        let kind = conflict.resolution_kind().ok_or(refusal)?;
        match choice {
            Choice::Value(side) => {
                let Subject::Field { entity, column } = conflict.subject() else {
                    return Err(refusal);
                };
                if kind != Kind::Value {
                    return Err(refusal);
                }
                self.fields.insert(
                    (entity.identity().ok_or(refusal)?, column.locator().clone()),
                    side,
                );
            }
            Choice::Relation(resolution) => {
                if kind != Kind::Relation {
                    return Err(refusal);
                }
                self.resolve_relation(conflict.subject(), resolution)?;
            }
            Choice::Lifecycle(resolution) => {
                let Subject::EntityLifecycle { entity } = conflict.subject() else {
                    return Err(refusal);
                };
                if kind != Kind::Lifecycle {
                    return Err(refusal);
                }
                self.lifecycle
                    .insert(entity.identity().ok_or(refusal)?, resolution);
            }
            Choice::Naming(posture) => {
                let Subject::Naming { name } = conflict.subject() else {
                    return Err(refusal);
                };
                self.names.insert(*name, posture);
            }
        }
        Ok(())
    }

    fn resolve_relation(
        &mut self,
        subject: &Subject,
        resolution: WorthQueryRelationResolution,
    ) -> Result<(), WorthQueryUnresolvableConflict> {
        let refusal = WorthQueryUnresolvableConflict;
        if let Subject::RelationField {
            relation: Some(id),
            column,
            ..
        } = subject
        {
            self.payloads
                .insert((*id, column.locator().clone()), resolution);
            return Ok(());
        }
        let Subject::Relation {
            relation: Some(id), ..
        } = subject
        else {
            return Err(refusal);
        };
        let side = match resolution {
            WorthQueryRelationResolution::KeepTarget => WorthQueryResolvedSide::Target,
            WorthQueryRelationResolution::KeepSource => WorthQueryResolvedSide::Source,
            WorthQueryRelationResolution::KeepBothWithPayload(_) => return Err(refusal),
        };
        self.relations.insert(*id, side);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self == &Self::NONE
    }

    pub(super) fn lifecycle_choices(
        &self,
    ) -> impl Iterator<Item = (EntityId, WorthQueryLifecycleResolution)> + '_ {
        self.lifecycle.iter().map(|(id, choice)| (*id, *choice))
    }

    pub(super) fn lifecycle(&self, entity: EntityId) -> Option<WorthQueryLifecycleResolution> {
        self.lifecycle.get(&entity).copied()
    }

    pub(super) fn relation(&self, relation: RelationId) -> Option<WorthQueryResolvedSide> {
        self.relations.get(&relation).copied()
    }

    pub(super) fn payload(
        &self,
        relation: RelationId,
        locator: &AspectFieldLocator,
    ) -> Option<&WorthQueryRelationResolution> {
        self.payloads.get(&(relation, locator.clone()))
    }

    pub(super) fn naming(
        &self,
        name: PersistentNameKey,
    ) -> Option<WorthQueryNamingResolutionPosture> {
        self.names.get(&name).copied()
    }

    pub(super) fn field(
        &self,
        entity: EntityId,
        locator: &AspectFieldLocator,
    ) -> Option<WorthQueryResolvedSide> {
        self.fields.get(&(entity, locator.clone())).copied()
    }
}
