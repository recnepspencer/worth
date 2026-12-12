//! A draft carries normalized source edits and a writer fence. A selected
//! immutable root is held by its movement and cannot rebase.
use super::{Observation, Observes};
use crate::indexes::{GroupEdit, IndexProbe, IndexSet};
use crate::rows::{aspect_key, require, Draft, RowSpace};
use crate::schema::{contribution, IndexDecl, InvariantDecl, Schema};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};

pub(crate) type FloorEdits = BTreeMap<SchemaAspectId, Vec<GroupEdit>>;

pub(crate) enum FloorCheck<'a> {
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
    /// A preview of an uncovered source must also consider unchanged
    /// visible groups. This observation cannot issue a coverage stamp.
    pub(crate) fn review(
        schema: &Schema,
        base: &IndexSet,
        rows: &RowSpace,
        observes: Option<&Observes>,
    ) -> Result<(), Error> {
        let mut check = match observes {
            Some(reader) => FloorCheck::Review(base, reader, rows),
            None => FloorCheck::Selected(base),
        };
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
        let (base, changes) = match self {
            Self::Draft { base, edits, .. } => (
                *base,
                edits
                    .remove(&aspect)
                    .ok_or(Error::Schema("unprepared floor"))?,
            ),
            Self::Selected(base) | Self::Review(base, ..) => (*base, Vec::new()),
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
        if let Self::Draft { probes, .. } = self {
            for probe in probes.iter() {
                if let IndexProbe::Group {
                    aspect: a,
                    owner,
                    bucket,
                    ..
                } = probe
                    && *a == aspect
                {
                    recorded.insert((*owner, *bucket));
                }
            }
        }
        for group @ (owner, bucket) in groups {
            if let Self::Review(_, observes, rows) = self
                && !observes(owner, Observation::Class(rows))?
            {
                continue;
            }
            if let Self::Draft {
                probes, preview, ..
            } = self
            {
                if let Some((observes, rows)) = preview
                    && !observes(owner, Observation::Class(rows))?
                {
                    continue;
                }
                if !recorded.contains(&group) {
                    probes.push(IndexProbe::Group {
                        aspect,
                        owner,
                        bucket,
                        seen: base.group_total(schema, slot, group)?,
                    });
                }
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
    let Some(IndexDecl::GroupSum { sources, .. }) = schema.indexes().get(slot) else {
        return Err(Error::Schema("expected measured slot"));
    };
    let class = schema
        .classes()
        .child(rule.table)
        .ok_or(Error::Schema("group class"))?;
    for (id, _) in super::scoped::table_rows(draft, rule.table)? {
        let at = require(draft, id)?;
        let [a, b, c] = sources.map(|key| draft.get(&aspect_key(at, id, key)));
        let (owner, bucket, _) =
            contribution(class.owner, [a?.as_deref(), b?.as_deref(), c?.as_deref()])
                .map_err(Error::Corrupt)?;
        groups.insert((owner, bucket));
    }
    Ok(())
}
