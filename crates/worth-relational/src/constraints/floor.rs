//! A draft carries normalized source edits and a writer fence. A selected
//! immutable root is held by its movement and cannot rebase.
use super::{Observation, Observes};
use crate::indexes::{GroupEdit, IndexProbe, IndexSet};
use crate::rows::{aspect_key, require, Draft, RowSpace, StoredCell};
use crate::schema::{contribution, InvariantDecl, Schema};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};

pub(crate) type FloorEdits = BTreeMap<SchemaAspectId, Vec<GroupEdit>>;

pub enum FloorCheck<'a> {
    Draft {
        base: &'a IndexSet,
        edits: FloorEdits,
        probes: &'a mut Vec<IndexProbe>,
        preview: Option<(&'a Observes, RowSpace)>,
    },
    Selected(&'a IndexSet),
    Review(&'a IndexSet, &'a Observes, &'a RowSpace),
}

impl FloorCheck<'_> {
    /// A reader's preview of an uncovered source must also consider
    /// unchanged groups it observes. This observation cannot issue a
    /// coverage stamp; a trusted preview reconciles as the merge does.
    pub fn review(
        schema: &Schema,
        base: &IndexSet,
        rows: &RowSpace,
        observes: &Observes,
    ) -> Result<(), Error> {
        let mut check = FloorCheck::Review(base, observes, rows);
        let mut draft = Draft::new(rows.clone());
        for rule in schema.invariants() {
            if let crate::schema::InvariantInput::Nonnegative(aspect) = rule.input {
                check.decide(schema, rule, aspect, &mut draft, true)?;
            }
        }
        Ok(())
    }

    pub(super) fn decide(
        &mut self,
        schema: &Schema,
        rule: &InvariantDecl,
        aspect: SchemaAspectId,
        draft: &mut Draft,
        whole: bool,
    ) -> Result<(), Error> {
        let slot = schema.group_slot(aspect)?;
        let (base, changes, mut probes, review) = match self {
            Self::Draft {
                base,
                edits,
                probes,
                preview,
            } => (
                *base,
                edits
                    .remove(&aspect)
                    .ok_or(Error::Schema("unprepared floor"))?,
                Some(probes),
                preview.as_ref().map(|(reader, rows)| (*reader, rows)),
            ),
            Self::Selected(base) => (*base, Vec::new(), None, None),
            Self::Review(base, reader, rows) => (*base, Vec::new(), None, Some((*reader, *rows))),
        };
        let mut groups = BTreeSet::new();
        for (before, after) in &changes {
            for ((owner, bucket, _), _) in before.iter().chain(after) {
                groups.insert((*owner, *bucket));
            }
        }
        if whole {
            existing(schema, rule, slot, draft, &mut groups)?;
        }
        if groups.is_empty() {
            return Ok(());
        }
        let candidate = base.group_prefix(schema, slot, changes)?;
        let mut recorded = BTreeSet::new();
        if let Some(probes) = &probes {
            recorded.extend(
                probes
                    .iter()
                    .filter_map(|p| p.group_seen(aspect).map(|(g, _)| g)),
            );
        }
        for group @ (owner, bucket) in groups {
            if let Some((observes, rows)) = review
                && !observes(owner, Observation::Class(rows))?
            {
                continue;
            }
            if let Some(probes) = &mut probes
                && !recorded.contains(&group)
            {
                probes.push(IndexProbe::Group {
                    aspect,
                    owner,
                    bucket,
                    seen: base.group_total(schema, slot, group)?,
                });
            }
            if candidate(group)?.1 < 0 {
                return Err(Error::RuleViolated {
                    rule: rule.name,
                    message: "the group total would be negative".into(),
                });
            }
        }
        Ok(())
    }
}

/// Only reconciliation enumerates memberships. Read authored facts because
/// the proposed migration or merge need not have settled its outputs yet.
fn existing(
    schema: &Schema,
    rule: &InvariantDecl,
    slot: usize,
    draft: &mut Draft,
    groups: &mut BTreeSet<(EntityId, i64)>,
) -> Result<(), Error> {
    let aspect = schema
        .indexes()
        .get(slot)
        .ok_or(Error::Schema("missing reduction"))?
        .aspect();
    let sources = schema.reduction(aspect)?.signed_sources()?;
    let class = schema
        .classes()
        .child(rule.table)
        .ok_or(Error::Schema("group class"))?;
    for (id, _) in super::scoped::table_rows(draft, rule.table)? {
        let at = require(draft, id)?;
        let [a, b, c] = sources.map(|key| draft.get(&aspect_key(at, id, key)));
        let (owner, bucket, _) = contribution(
            class.owner,
            [a?, b?, c?]
                .each_ref()
                .map(|c| c.as_ref().and_then(StoredCell::inline)),
        )
        .map_err(Error::Corrupt)?;
        groups.insert((owner, bucket));
    }
    Ok(())
}
