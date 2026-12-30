//! Invariant rollout: the canonical digest of a program's declared row
//! rules, and how a home treats a branch whose rows were last checked
//! against another set.

use std::collections::BTreeSet;

use worth_id::{Derivation, Domain, SchemaAspectId};

use super::{IndexDecl, InvariantInput, InvariantSetDigest, Schema};
use crate::Error;

/// The digest of `invariants`, `unique`, `one_of`, the `isolated`
/// aspects and the co-disclosure `classes`, independent of declaration
/// order.
pub(super) fn digest(
    schema: &Schema,
    isolated: &[SchemaAspectId],
) -> Result<InvariantSetDigest, Error> {
    let catalog = &schema.0;
    let (unique, one_of, classes) = (&catalog.unique, &catalog.one_of, &catalog.classes);
    let mut rules = BTreeSet::new();
    if !catalog.links.is_empty() || !catalog.topological.is_empty() {
        rules.insert(
            schema
                .bind_links(Derivation::new(Domain::InvariantSet))
                .finish(),
        );
    }
    for invariant in &catalog.invariants {
        let InvariantInput::Nonnegative(aspect) = invariant.input else {
            rules.insert(invariant.dependencies().digest(invariant.name));
            continue;
        };
        let position = schema.group_slot(aspect)?;
        let Some(IndexDecl::Reduction { unit, .. }) = schema.indexes().get(position) else {
            return Err(Error::Schema("missing measured floor input"));
        };
        let hash = Derivation::new(Domain::InvariantSet)
            .framed(b"nonnegative")
            .framed(invariant.name.as_bytes())
            .framed(b">=")
            .fixed(&0i128.to_le_bytes());
        let hash = schema.index_binding(hash, aspect)?;
        rules.insert(schema.group_binding(hash, position, aspect, unit)?.finish());
    }
    Ok(InvariantSetDigest::of(
        rules, unique, one_of, isolated, classes,
    ))
}
