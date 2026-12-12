//! Index probes an action ran, kept so the writer fence can re-run them. A
//! spatial query reads cells of a derived index, not rows, so no row range
//! stands for it: the fence asks the current head the same question and
//! refuses the commit when the answer moved — including when the action's
//! own answer was empty and a racing commit put an entity in the box.

use crate::indexes::IndexSet;
use crate::schema::Schema;
use crate::{ConflictReason, Error};

pub(super) use crate::indexes::{IndexProbe, IndexQuery};

/// Refuses when any probe answers differently on `now`.
pub(super) fn probes_hold(
    schema: &Schema,
    probes: &[IndexProbe],
    now: &IndexSet,
) -> Result<(), Error> {
    for probe in probes {
        let changed = match probe {
            IndexProbe::Selection {
                aspect,
                owner,
                query,
                seen,
            } => query.answer(schema, now, *aspect, *owner)? != *seen,
            IndexProbe::Group {
                aspect,
                owner,
                bucket,
                seen,
            } => now.group_total(schema, schema.group_slot(*aspect)?, (*owner, *bucket))? != *seen,
        };
        if changed {
            return Err(Error::Conflict(ConflictReason::ReadSetChanged));
        }
    }
    Ok(())
}
