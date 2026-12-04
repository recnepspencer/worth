//! Select feature changes from the edit's exact first-parent touch graph.
use std::collections::BTreeSet;
use worth_relational::facade::{
    history::{CommitId, RelationalDescriptiveTouch as Touch},
    identity::{EntityId, KindId},
    transactions::RecordRef,
};

use super::WorthQueryApplicationCommittedChanges;

impl WorthQueryApplicationCommittedChanges {
    /// Returns covered feature identities from a one-commit touch span.
    /// A missing or inexact span cannot establish complete coverage.
    pub fn feature_touches(
        &self,
        after: Option<CommitId>,
        feature: KindId,
        dependency: KindId,
    ) -> Option<BTreeSet<EntityId>> {
        if self.envelope.commit.parents.first().copied() != after {
            return None;
        }
        let touches = self.envelope.descriptive_touches().exact_touches()?;
        let mut typed = BTreeSet::new();
        let mut features = BTreeSet::new();
        for touch in touches {
            match *touch {
                Touch::EntityLifecycle { entity, kind }
                | Touch::FieldRevision {
                    record: RecordRef::Entity(entity),
                    kind,
                    ..
                } => {
                    typed.insert(entity);
                    if kind == feature {
                        features.insert(entity);
                    }
                }
                Touch::RelationMembership {
                    kind,
                    source,
                    target,
                    ..
                } if kind == dependency => {
                    features.extend([source, target]);
                }
                _ => {}
            }
        }
        // An opaque entity aspect has no field kind. Refuse coverage when
        // the same exact span cannot identify the affected record's kind.
        for touch in touches {
            if let Touch::AspectRevision {
                record: RecordRef::Entity(entity),
                ..
            } = touch
                && !typed.contains(entity)
            {
                return None;
            }
        }
        Some(features)
    }
}
