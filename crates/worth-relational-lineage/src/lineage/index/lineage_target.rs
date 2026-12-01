//! The subject-preserving native binding of a persistent name.

use crate::contracts::identity::data::primitives::LineageId;
use crate::contracts::lineage::data::name_resolution::{PersistentNameKey, PersistentNameTarget};
use crate::contracts::lineage::data::naming::PersistentNameIdentity;

use super::{LineageHolder, PersistentNameIndexDenial};

pub(super) fn target_for(
    key: PersistentNameKey,
    name: PersistentNameIdentity,
    holder: LineageHolder,
    lineage: LineageId,
) -> Result<PersistentNameTarget, PersistentNameIndexDenial> {
    match (key, holder) {
        (PersistentNameKey::Entity(_), LineageHolder::Entity(entity)) => {
            Ok(PersistentNameTarget::Entity {
                name,
                entity,
                lineage,
            })
        }
        (PersistentNameKey::Relation(_), LineageHolder::Relation(relation)) => {
            Ok(PersistentNameTarget::Relation {
                name,
                relation,
                lineage,
            })
        }
        _ => Err(PersistentNameIndexDenial::InvalidTransition {
            name: key,
            detail: "a name's record differs from its subject class",
        }),
    }
}

pub(super) const fn live_lineage(target: &PersistentNameTarget) -> Option<LineageId> {
    match target {
        PersistentNameTarget::Entity { lineage, .. }
        | PersistentNameTarget::Relation { lineage, .. } => Some(*lineage),
        PersistentNameTarget::Group { .. } => None,
    }
}
