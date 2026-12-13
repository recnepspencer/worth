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
use worth_value::Timestamp;

pub(super) use crate::indexes::{IndexProbe, IndexQuery};

impl super::Tx {
    pub(crate) fn refresh_probe_authority(&mut self, now: Timestamp) {
        for probe in self.probes.get_mut() {
            if let IndexProbe::Gap {
                audience: Some(actor),
                ..
            }
            | IndexProbe::Selection {
                audience: Some(actor),
                ..
            } = probe
            {
                *actor = actor.as_of(now);
            }
        }
    }
}

impl super::Prepared {
    /// Scoped probes share the transaction's audience. Gate probes and
    /// raw spatial reads have no disclosure predicate.
    pub fn probe_audience(&self) -> Option<Audience> {
        self.probes.0.iter().find_map(|probe| match probe {
            IndexProbe::Gap { audience, .. } | IndexProbe::Selection { audience, .. } => *audience,
            IndexProbe::Group { .. } | IndexProbe::Producer { .. } => None,
        })
    }
}

/// Preserve entity order and propagate disclosure failures.
pub(super) fn selection(
    ids: Vec<EntityId>,
    mut visible: impl FnMut(EntityId) -> Result<bool, Error>,
) -> Result<Vec<EntityId>, Error> {
    ids.into_iter()
        .filter_map(|id| visible(id).map(|allowed| allowed.then_some(id)).transpose())
        .collect()
}

/// If our edits displaced the opening winner, it can still be first on
/// both unedited heads while a concurrent edit changes its replacement.
/// Recheck those answers after applying our edits to the receiving head.
pub(super) fn displaced_winners(
    probes: &[IndexProbe],
) -> impl Iterator<Item = &crate::indexes::Watch> {
    probes.iter().filter_map(|probe| {
        let IndexProbe::Producer { watch, seen } = probe else {
            return None;
        };
        watch.displaced(seen).then_some(watch)
    })
}

/// Refuses when any probe answers differently on `now`.
pub(super) fn probes_hold(
    schema: &Schema,
    probes: &[IndexProbe],
    now: &IndexSet,
    rows: &RowSpace,
    home: &RowSpace,
    at: Option<Timestamp>,
) -> Result<(), Error> {
    let disclosed = |audience: Option<Audience>, aspect| {
        let effective = audience.map(|actor| actor.as_of(at.unwrap_or(actor.at())));
        visibility(schema, effective, rows, home, aspect)
    };
    for probe in probes {
        let changed = match probe {
            IndexProbe::Producer { watch, seen } => watch.observe(schema, now, rows)? != *seen,
            IndexProbe::Gap {
                aspect,
                owner,
                audience,
                range,
                ..
            } => {
                let visible = disclosed(*audience, *aspect);
                &now.gap(schema, *aspect, *owner, range.clone(), *audience, visible)? != probe
            }
            IndexProbe::Selection {
                aspect,
                owner,
                query,
                seen,
                audience,
            } => {
                let ids = now.answer(schema, query, *aspect, *owner)?;
                if audience.is_some() {
                    selection(ids, disclosed(*audience, *aspect))? != *seen
                } else {
                    ids != *seen
                }
            }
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
            .opening_aspects(id, &[aspect], None)?
            .is_some_and(|bits| bits == [true]))
    }
}
