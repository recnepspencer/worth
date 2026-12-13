//! Index probes an action ran, kept so the writer fence can re-run them. A
//! spatial query reads cells of a derived index, not rows, so no row range
//! stands for it: the fence asks the current head the same question and
//! refuses the commit when the answer moved — including when the action's
//! own answer was empty and a racing commit put an entity in the box.

use super::FieldReader;
use crate::indexes::IndexSet;
use crate::rows::{Draft, RowSpace};
use crate::schema::Schema;
use crate::{ConflictReason, Error};
use worth_authz::Audience;
use worth_id::{EntityId, SchemaAspectId};

pub(super) use crate::indexes::{IndexProbe, IndexQuery};

/// Refuses when any probe answers differently on `now`.
pub(super) fn probes_hold(
    schema: &Schema,
    probes: &[IndexProbe],
    now: &IndexSet,
    rows: &RowSpace,
    home: &RowSpace,
) -> Result<(), Error> {
    for probe in probes {
        let changed = match probe {
            IndexProbe::Gap {
                aspect,
                owner,
                audience,
                range,
                ..
            } => {
                let visible = visibility(schema, *audience, rows, home, *aspect);
                &now.gap(schema, *aspect, *owner, range.clone(), *audience, visible)? != probe
            }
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

/// Keep directory and grant reads for skipped keys out of the transaction.
/// The fence compares disclosed entries on both roots, so newly visible
/// candidates still invalidate even when the key itself did not move.
pub(super) fn visibility<'a>(
    schema: &'a Schema,
    audience: Option<Audience>,
    rows: &RowSpace,
    home: &RowSpace,
    aspect: SchemaAspectId,
) -> impl FnMut(EntityId) -> Result<bool, Error> + 'a {
    let mut rows = Draft::new(rows.clone());
    let mut home = Draft::new(home.clone());
    move |id| {
        let Some(audience) = audience else {
            return Ok(true);
        };
        let mut reader = FieldReader {
            schema,
            audience,
            rows: &mut rows,
            home: &mut home,
            committed: true,
            prefix: None,
        };
        Ok(reader
            .opening_aspects(id, &[aspect])?
            .is_some_and(|bits| bits == [true]))
    }
}
