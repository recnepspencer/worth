//! Which side a merge keeps of a field it could not decide.
use std::collections::BTreeMap;

use worth_foundational::facade::AspectFieldLocator;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::lineage::PersistentNameKey;
use worth_relational::facade::transactions::RecordRef;

use super::conflict::{WorthQueryConflictSubject as Subject, WorthQueryMergeConflict};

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

/// A conflict no side choice settles: anything but one field of one record
/// the whole product names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryUnresolvableConflict;

/// The sides chosen for a merge's field conflicts. A field nobody chose a side
/// of stays a conflict.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorthQueryMergeResolutions {
    fields: BTreeMap<(RecordRef, AspectFieldLocator), WorthQueryResolvedSide>,
    names: BTreeMap<PersistentNameKey, WorthQueryNamingResolutionPosture>,
}

impl WorthQueryMergeResolutions {
    pub(super) const NONE: Self = Self {
        fields: BTreeMap::new(),
        names: BTreeMap::new(),
    };

    /// Keep `side` of the field `conflict` is about.
    pub fn resolve(
        &mut self,
        conflict: &WorthQueryMergeConflict,
        side: WorthQueryResolvedSide,
    ) -> Result<(), WorthQueryUnresolvableConflict> {
        let (identity, column) = match conflict.subject() {
            Subject::Field { entity, column } => (entity.identity().map(RecordRef::Entity), column),
            Subject::RelationField {
                relation, column, ..
            } => (relation.map(RecordRef::Relation), column),
            _ => return Err(WorthQueryUnresolvableConflict),
        };
        let identity = identity.ok_or(WorthQueryUnresolvableConflict)?;
        self.fields
            .insert((identity, column.locator().clone()), side);
        Ok(())
    }

    pub fn resolve_naming(
        &mut self,
        conflict: &WorthQueryMergeConflict,
        posture: WorthQueryNamingResolutionPosture,
    ) -> Result<(), WorthQueryUnresolvableConflict> {
        let Subject::Naming { name } = conflict.subject() else {
            return Err(WorthQueryUnresolvableConflict);
        };
        self.names.insert(*name, posture);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.names.is_empty()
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
        self.record_field(RecordRef::Entity(entity), locator)
    }

    pub(super) fn record_field(
        &self,
        record: RecordRef,
        locator: &AspectFieldLocator,
    ) -> Option<WorthQueryResolvedSide> {
        self.fields.get(&(record, locator.clone())).copied()
    }
}
