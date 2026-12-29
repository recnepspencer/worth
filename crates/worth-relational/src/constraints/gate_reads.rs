//! Changed-row invariants and gates read candidate index roots. Only a
//! sealing writer has to re-prove its predicates under the writer lock.
use super::followed::read_row;
use crate::indexes::{IndexProbe, IndexQuery, IndexSet};
use crate::regions::Lane;
use crate::rows::{in_range, named, out_range, Draft, RowSpace};
use crate::schema::{Attempt, CheckReads, EdgeDirection, GateReads, Schema, ScopedRow};
use crate::Error;
use std::cell::RefCell;
use worth_authz::Audience;
use worth_exec::{ChargedBytes, Work};
use worth_id::{usize_to_u64, EntityId, SchemaAspectId, TableId};

/// Opening authority is supplied by the transaction. A trusted gate
/// has no audience and evaluates the entire candidate.
pub(crate) enum RuleRead<'a> {
    Row(&'a [SchemaAspectId]),
    Membership(SchemaAspectId),
}

type Disclosure<'a> = dyn FnMut(&mut Draft, EntityId, RuleRead<'_>) -> Result<bool, Error> + 'a;

pub(crate) struct RuleAccess<'a> {
    pub(crate) audience: Option<Audience>,
    pub(crate) disclose: &'a mut Disclosure<'a>,
}

impl RuleAccess<'_> {
    pub(super) fn visible(
        &mut self,
        draft: &mut Draft,
        id: EntityId,
        fields: &[SchemaAspectId],
    ) -> Result<bool, Error> {
        (self.disclose)(draft, id, RuleRead::Row(fields))
    }
}

pub(crate) struct RuleIndexes<'a> {
    pub(crate) work: &'a Work,
    pub(crate) schema: &'a Schema,
    pub(crate) candidate: &'a IndexSet,
    pub(crate) fence: Option<(&'a IndexSet, &'a mut Vec<IndexProbe>)>,
}

/// Decides a scope that reads nothing beyond its rows. The check can still
/// charge `work`, and a stop it met refuses the decision.
pub(super) fn decide_rows<T>(
    work: &Work,
    check: impl FnOnce(CheckReads<'_>) -> T,
) -> Result<T, Error> {
    let attempt = Attempt::begin(work)?;
    let answer = check(CheckReads {
        charge: &|units| attempt.charge(units).ok(),
        lookups: None,
    });
    attempt.conclude(answer)
}

impl RuleIndexes<'_> {
    pub(super) fn decide<T>(
        &mut self,
        (table, fields): (TableId, &[SchemaAspectId]),
        draft: &mut Draft,
        (prior, changed): (&RowSpace, &[ScopedRow]),
        access: &mut RuleAccess<'_>,
        check: impl FnOnce(CheckReads<'_>) -> T,
    ) -> Result<T, Error> {
        let work = self.work;
        let start = work.ledger().work_units();
        let reader = RefCell::new((self, draft, access));
        let attempt = Attempt::begin(work)?;
        let probe = |aspect, owner, query: IndexQuery| {
            let probe = || {
                let (indexes, draft, access) = &mut *reader.borrow_mut();
                indexes.probe((table, fields), draft, access, (aspect, owner), &query)
            };
            attempt.step(probe).ok()
        };
        let before = |kind, id, direction| {
            let endpoints = || {
                let (indexes, draft, access) = &mut *reader.borrow_mut();
                indexes.endpoints((prior, changed), draft, access, (kind, id, direction))
            };
            attempt.step(endpoints).ok()
        };
        let reads = GateReads {
            work: &|| work.ledger().work_units() - start,
            probe: &probe,
            before: &before,
        };
        let answer = check(CheckReads {
            charge: &|units| attempt.charge(units).ok(),
            lookups: Some(reads),
        });
        attempt.conclude(answer)
    }

    fn probe(
        &mut self,
        (table, fields): (TableId, &[SchemaAspectId]),
        draft: &mut Draft,
        access: &mut RuleAccess<'_>,
        (aspect, owner): (SchemaAspectId, Option<EntityId>),
        query: &IndexQuery,
    ) -> Result<Vec<ScopedRow>, Error> {
        self.work.charge(1, ChargedBytes::ZERO)?;
        if let Some(id) = owner
            && (crate::rows::locate(draft, id)?.is_none() || !access.visible(draft, id, &[])?)
        {
            return Ok(Vec::new());
        }
        let ids = self.candidate.tracked(
            self.schema,
            Lane::of(aspect, owner),
            query,
            self.fence
                .as_mut()
                .map(|(base, probes)| (*base, &mut **probes)),
            access.audience,
            |id| (access.disclose)(draft, id, RuleRead::Membership(aspect)),
        )?;
        let ids = IndexSet::refine(self.schema, draft, aspect, query, ids)?;
        let mut hits = Vec::new();
        for id in ids {
            if id.table() != table {
                return Err(Error::Schema("rule index has another table"));
            }
            if !access.visible(draft, id, fields)? {
                return Err(Error::Schema(
                    "a rule probe requires a fully disclosed record",
                ));
            }
            self.work.charge(1, ChargedBytes::ZERO)?;
            hits.push(
                read_row(draft, id, fields)?.ok_or(Error::Corrupt("missing rule index row"))?,
            );
        }
        Ok(hits)
    }

    fn endpoints(
        &self,
        (prior, changed): (&RowSpace, &[ScopedRow]),
        draft: &mut Draft,
        access: &mut RuleAccess<'_>,
        (kind, id, direction): (u32, EntityId, EdgeDirection),
    ) -> Result<Vec<EntityId>, Error> {
        if changed.binary_search_by_key(&id, |r| r.entity).is_err() {
            return Err(Error::Schema("prior endpoints require a changed row"));
        }
        self.schema.relation(kind)?;
        let range = match direction {
            EdgeDirection::Out => out_range(id, kind),
            EdgeDirection::In => in_range(id, kind),
            EdgeDirection::Both => return Err(Error::Schema("choose one endpoint direction")),
        };
        self.work.charge(1, ChargedBytes::ZERO)?;
        draft.note_range_read(&range)?;
        let mut ids = Vec::new();
        prior.scan_while(&range, |key, half| {
            if let Some(edge) = named(half.cell())
                && !access.visible(draft, edge, &[])?
            {
                return Ok(true);
            }
            if access.visible(draft, key.item(), &[])? {
                ids.push(key.item());
            }
            Ok(true)
        })?;
        self.work
            .charge(usize_to_u64(ids.len()), ChargedBytes::ZERO)?;
        Ok(ids)
    }
}
