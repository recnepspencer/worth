//! Single-owner relations whose children hold a key unique under their owner.
use super::super::{ApplicationFieldPresence, ApplicationSchemaMember};
use super::{ApplicationRelationCardinality, ApplicationRelationDeletionPolicy};
use std::collections::{BTreeMap, BTreeSet};

/// The child column that keys one owned relation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ApplicationOwnedChildKey {
    child: &'static str,
    aspect: &'static str,
    field: &'static str,
}

impl ApplicationOwnedChildKey {
    pub(in crate::application_schema) const fn new(
        child: &'static str,
        aspect: &'static str,
        field: &'static str,
    ) -> Self {
        Self {
            child,
            aspect,
            field,
        }
    }
}

/// `owned(key = .., cascade_delete = ..)`: sources are children, the target is
/// their one owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ApplicationRelationOwnership {
    key: ApplicationOwnedChildKey,
    cascade_delete: bool,
}

impl ApplicationRelationOwnership {
    /// Refuses, at constant evaluation, a relation whose children do not each
    /// have exactly one owner or whose owners are bounded.
    pub const fn new(
        key: ApplicationOwnedChildKey,
        cascade_delete: bool,
        cardinality: ApplicationRelationCardinality,
    ) -> Self {
        assert!(
            single_owner(cardinality),
            "`owned(..)` requires exactly one owner per child and any number of children per \
             owner; declare `cardinality = ApplicationRelationCardinality::exactly_one_target()`"
        );
        Self {
            key,
            cascade_delete,
        }
    }
}

/// Owned child-key meaning at schema erasure and portable-record boundaries.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ApplicationRelationOwnershipRecord {
    pub child: String,
    pub aspect: String,
    pub field: String,
    pub cascade_delete: bool,
}

impl From<ApplicationRelationOwnership> for ApplicationRelationOwnershipRecord {
    fn from(authored: ApplicationRelationOwnership) -> Self {
        Self {
            child: authored.key.child.to_owned(),
            aspect: authored.key.aspect.to_owned(),
            field: authored.key.field.to_owned(),
            cascade_delete: authored.cascade_delete,
        }
    }
}

/// Why an owned relation declares no coherent ownership.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationRelationOwnershipDenial {
    /// Each child needs exactly one owner and owners any number of children.
    OwnerCardinality,
    /// The key column is not a column of the relation's source entity.
    KeyNotOnChild,
    /// The key must be a required, equality-queryable field of the child.
    KeyNotRequiredEqualityField,
    /// The child already has an owner through another owned relation.
    SecondOwner,
    /// `cascade_delete = true` is exactly `CascadeDeleteEntities`, and an owned
    /// relation without it is exactly `RejectDeleteWithLiveRelations`.
    DeletionPolicy,
    /// Cascading ownership returns to an entity kind it started from.
    CascadeCycle,
}

const fn single_owner(cardinality: ApplicationRelationCardinality) -> bool {
    matches!(
        (cardinality.source_min, cardinality.source_max),
        (Some(1), Some(1))
    ) && matches!(
        (cardinality.target_min, cardinality.target_max),
        (None, None)
    )
}

/// Validate every owned relation of one completed schema.
pub(super) fn validate(
    members: &[ApplicationSchemaMember],
) -> Result<(), (String, ApplicationRelationOwnershipDenial)> {
    use ApplicationRelationOwnershipDenial as Denial;
    let mut owned_children = BTreeSet::new();
    let mut cascades = BTreeMap::<&str, Vec<(&str, &str)>>::new();
    for member in members {
        let ApplicationSchemaMember::Relation {
            relation,
            from,
            to,
            integrity,
        } = member
        else {
            continue;
        };
        let deny = |cause| Err((relation.clone(), cause));
        let cascading =
            integrity.deletion == ApplicationRelationDeletionPolicy::CascadeDeleteEntities;
        let Some(ownership) = &integrity.owned else {
            if cascading {
                return deny(Denial::DeletionPolicy);
            }
            continue;
        };
        let required = if ownership.cascade_delete {
            ApplicationRelationDeletionPolicy::CascadeDeleteEntities
        } else {
            ApplicationRelationDeletionPolicy::RejectDeleteWithLiveRelations
        };
        if integrity.deletion != required {
            return deny(Denial::DeletionPolicy);
        }
        if !single_owner(integrity.cardinality) {
            return deny(Denial::OwnerCardinality);
        }
        if ownership.child != *from {
            return deny(Denial::KeyNotOnChild);
        }
        if !is_key_field(members, ownership) {
            return deny(Denial::KeyNotRequiredEqualityField);
        }
        if !owned_children.insert(from.as_str()) {
            return deny(Denial::SecondOwner);
        }
        if cascading {
            cascades
                .entry(to.as_str())
                .or_default()
                .push((from.as_str(), relation.as_str()));
        }
    }
    reject_cascade_cycle(&cascades)
}

fn is_key_field(
    members: &[ApplicationSchemaMember],
    ownership: &ApplicationRelationOwnershipRecord,
) -> bool {
    members.iter().any(|member| {
        matches!(
            member,
            ApplicationSchemaMember::Field {
                entity,
                aspect,
                field,
                presence: ApplicationFieldPresence::Required,
                equality_queryable: true,
                ..
            } if *entity == ownership.child
                && *aspect == ownership.aspect
                && *field == ownership.field
        )
    })
}

/// Each child kind has at most one owner, so every cycle is reachable by
/// walking down from one of its own kinds.
fn reject_cascade_cycle(
    cascades: &BTreeMap<&str, Vec<(&str, &str)>>,
) -> Result<(), (String, ApplicationRelationOwnershipDenial)> {
    for root in cascades.keys() {
        let mut visited = BTreeSet::new();
        let mut frontier = vec![*root];
        while let Some(owner) = frontier.pop() {
            for (child, relation) in cascades.get(owner).into_iter().flatten() {
                if child == root {
                    return Err((
                        (*relation).to_owned(),
                        ApplicationRelationOwnershipDenial::CascadeCycle,
                    ));
                }
                if visited.insert(*child) {
                    frontier.push(child);
                }
            }
        }
    }
    Ok(())
}
