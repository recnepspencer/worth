//! Translate declared lookups and prior images for a single rule decision.
use super::{rule::stored, EntityLayout};
use crate::Error;
use std::collections::BTreeMap;
use worth_query_decl::{Prior, StoredRow};
use worth_relational::{RowBefore, ScopedRow};

pub(super) struct Lookups {
    pub(super) indexes: BTreeMap<&'static str, super::LoweredIndex>,
    pub(super) kinds: BTreeMap<&'static str, u32>,
}

fn unsupported(name: &str) -> worth_query_decl::Error {
    worth_query_decl::Error::InvalidDeclaration {
        item: name.into(),
        reason: "unsupported rule lookup".into(),
    }
}

impl Lookups {
    pub(super) fn decide<T>(
        &self,
        layout: &EntityLayout,
        reads: Option<worth_relational::GateReads<'_>>,
        check: impl FnOnce(Option<worth_query_decl::GateReads<'_>>) -> T,
    ) -> Option<T> {
        let Some(read) = reads else {
            return Some(check(None));
        };
        let invalid_probe = std::cell::Cell::new(false);
        let probe = |name: &'static str, owner, query: &worth_query_decl::IndexProbe| {
            let invalid = || {
                invalid_probe.set(true);
                unsupported(name)
            };
            let index = self
                .indexes
                .get(name)
                .filter(|i| i.table == layout.table)
                .ok_or_else(invalid)?;
            let predicate =
                super::Predicate::new(name, index.plan, query).map_err(|_| invalid())?;
            let found = (read.probe)(predicate.aspect, owner, predicate.query.clone())
                .ok_or_else(|| unsupported(name))?;
            let mut hits = Vec::new();
            for row in found {
                let hit = stored(layout, &row).map_err(|_| invalid())?;
                if predicate
                    .window
                    .as_ref()
                    .is_none_or(|window| window.admits(|i| hit.values().get(i)?.as_ref()))
                {
                    hits.push(hit);
                }
            }
            Ok(hits)
        };
        let before = |name: &'static str, id, direction| {
            let kind = self.kinds.get(name).ok_or_else(|| {
                invalid_probe.set(true);
                unsupported(name)
            })?;
            let direction = match direction {
                worth_query_decl::FollowDirection::Sources => worth_relational::WalkDirection::In,
                worth_query_decl::FollowDirection::Targets => worth_relational::WalkDirection::Out,
            };
            (read.before)(*kind, id, direction).ok_or_else(|| unsupported(name))
        };
        let readers = Some(worth_query_decl::GateReads {
            work: read.work,
            probe: &probe,
            before: &before,
        });
        let result = check(readers);
        (!invalid_probe.get()).then_some(result)
    }
}

/// One row of a rule's scope with how it stood before the movement, or
/// as it stood alone when the movement deleted it.
pub(super) fn subject(layout: &EntityLayout, row: &ScopedRow) -> Result<StoredRow, Error> {
    let prior = match &row.before {
        None => Prior::Unread,
        Some(RowBefore::Unchanged) => Prior::Unchanged,
        Some(RowBefore::Absent) => Prior::Absent,
        Some(RowBefore::Stood { scope, aspects }) => {
            let stood = ScopedRow {
                entity: row.entity,
                scope: *scope,
                aspects: aspects.clone(),
                neighbors: Vec::new(),
                before: None,
                deleted: false,
            };
            let stood = stored(layout, &stood)?;
            if row.deleted {
                return Ok(StoredRow::deleted(stood));
            }
            Prior::Stood(Box::new(stood))
        }
    };
    Ok(stored(layout, row)?.with_prior(prior))
}
