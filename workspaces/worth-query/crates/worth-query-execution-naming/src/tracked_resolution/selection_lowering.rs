//! Lowering a declared [`NameSelection`] onto Relational's selection at the
//! reader's basis.

use std::collections::BTreeSet;

use worth_query_declaration::facade::application_naming::NameSelection;
use worth_relational::facade::lineage::{
    PersistentNameKey, PersistentNameSelection, PersistentNameSubjectKind,
};

/// A declared selection as Relational's resolver takes it.
pub(crate) enum LoweredSelection {
    Relational(PersistentNameSelection),
    /// These requested carriers have no recorded birth at the basis, so no
    /// live descendant can be bounded by them until they are born.
    UnrecordedCarriers(Vec<[u8; 32]>),
}

/// Lowers `selection`, admitting each carrier only from a birth the index
/// recorded at the basis.
///
/// Complexity: O(carriers) expected probes.
pub(crate) fn lower_selection(
    selection: &NameSelection,
    recorded_name: impl Fn(PersistentNameSubjectKind, &[u8; 32]) -> Option<PersistentNameKey>,
) -> LoweredSelection {
    let lowered = match selection {
        NameSelection::Exact => PersistentNameSelection::Exact,
        NameSelection::AllDescendants => PersistentNameSelection::AllDescendants,
        NameSelection::KeepSide { discriminator } => PersistentNameSelection::KeepSide {
            discriminator: discriminator.as_bytes().to_vec(),
        },
        NameSelection::BoundedByCarriers { carriers } => {
            let mut lowered = BTreeSet::new();
            let mut unrecorded = Vec::new();
            for carrier in carriers.as_slice() {
                let recorded = recorded_name(PersistentNameSubjectKind::Entity, carrier.as_bytes())
                    .or_else(|| {
                        recorded_name(PersistentNameSubjectKind::Relation, carrier.as_bytes())
                    });
                match recorded {
                    Some(PersistentNameKey::Entity(identity))
                    | Some(PersistentNameKey::Relation(identity)) => {
                        lowered.insert(identity);
                    }
                    Some(PersistentNameKey::Group(_)) | None => {
                        unrecorded.push(*carrier.as_bytes());
                    }
                }
            }
            if !unrecorded.is_empty() {
                return LoweredSelection::UnrecordedCarriers(unrecorded);
            }
            PersistentNameSelection::BoundedByCarriers { carriers: lowered }
        }
    };
    LoweredSelection::Relational(lowered)
}
