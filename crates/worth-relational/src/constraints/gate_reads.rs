//! A gate reads the very index roots about to be published. Only a
//! sealing writer has to re-prove its predicates under the writer lock.
use super::{followed::read_row, Moved};
use crate::indexes::{IndexProbe, IndexQuery, IndexSet};
use crate::rows::{in_range, out_range, Draft};
use crate::schema::{
    GateDecl, GateLanding, GateReads, GateRefusal, InvariantScope, Schema, ScopedRow, WalkDirection,
};
use crate::Error;
use std::cell::RefCell;
use worth_exec::{ChargedBytes, Work};
use worth_id::{usize_to_u64, EntityId};

pub(crate) struct GateIndexes<'a> {
    pub(crate) schema: &'a Schema,
    pub(crate) candidate: &'a IndexSet,
    pub(crate) work: &'a Work,
    pub(crate) fence: Option<(&'a IndexSet, &'a mut Vec<IndexProbe>)>,
}

// A law cannot catch a storage or budget failure and vote to commit.
fn record<T>(failure: &RefCell<Option<Error>>, result: Result<T, Error>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            failure.borrow_mut().get_or_insert(error);
            None
        }
    }
}

impl GateIndexes<'_> {
    pub(super) fn decide(
        &mut self,
        gate: &GateDecl,
        landing: &GateLanding,
        rows: &[ScopedRow],
        draft: &mut Draft,
        moved: &Moved,
    ) -> Result<Result<(), GateRefusal>, Error> {
        let draft = RefCell::new(draft);
        let failure = RefCell::new(None);
        let fence = RefCell::new(&mut self.fence);
        let probe = |aspect, owner, query: IndexQuery| {
            let run = || {
                self.work.charge(1, ChargedBytes::ZERO)?;
                let ids = if matches!(query, IndexQuery::Neighbor { .. }) {
                    let (ids, range) =
                        self.candidate
                            .nearest(self.schema, aspect, owner, &query, |_| Ok(true))?;
                    if let Some((base, log)) = fence.borrow_mut().as_mut() {
                        log.push(base.gap(self.schema, aspect, owner, range, None, |_| Ok(true))?);
                    }
                    ids
                } else {
                    if let Some((base, log)) = fence.borrow_mut().as_mut() {
                        let seen = base.answer(self.schema, &query, aspect, owner)?;
                        log.push(IndexProbe::Selection {
                            audience: None,
                            owner,
                            aspect,
                            query: query.clone(),
                            seen,
                        });
                    }
                    self.candidate.answer(self.schema, &query, aspect, owner)?
                };
                self.work
                    .charge(usize_to_u64(ids.len()), ChargedBytes::ZERO)?;
                ids.into_iter()
                    .map(|id| {
                        if id.table() != gate.table() {
                            return Err(Error::Schema("gate index has another table"));
                        }
                        read_row(&mut draft.borrow_mut(), id, gate.reads())?
                            .ok_or(Error::Corrupt("missing gate index row"))
                    })
                    .collect::<Result<Vec<_>, Error>>()
            };
            record(&failure, run())
        };
        let before = |kind, id: EntityId, direction| {
            let run = || {
                if id.table() != gate.table() || !moved.changed.contains(&id) {
                    return Err(Error::Schema("prior endpoints require a changed row"));
                }
                self.schema.relation(kind)?;
                let range = match direction {
                    WalkDirection::Out => out_range(id, kind),
                    WalkDirection::In => in_range(id, kind),
                    WalkDirection::Both => {
                        return Err(Error::Schema("choose one endpoint direction"))
                    }
                };
                self.work.charge(1, ChargedBytes::ZERO)?;
                draft.borrow_mut().note_range_read(&range)?;
                let mut ids = Vec::new();
                moved.before.scan(&range, |key, _| ids.push(key.item()))?;
                self.work
                    .charge(usize_to_u64(ids.len()), ChargedBytes::ZERO)?;
                Ok(ids)
            };
            record(&failure, run())
        };
        let reads = GateReads {
            probe: &probe,
            before: &before,
        };
        let decision = gate.check(landing, InvariantScope::Changed, rows, Some(reads));
        match failure.into_inner() {
            Some(error) => Err(error),
            None => Ok(decision),
        }
    }
}
