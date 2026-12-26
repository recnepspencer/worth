//! Reconstruct the durable vocabulary only at write time. A coarse observation
//! without a representation in the current format stays resident only.
use super::{record, Cached, Error, MemoField, Pinned, Reading};
use crate::memo::{
    stored::{producer, Input},
    Probe,
};
use std::collections::{BTreeMap, BTreeSet};
use worth_query_decl::ProducerDecl;
use worth_relational::{ReadSession, RecordedRead as Read};

pub(super) fn fields(
    pinned: &Pinned,
    (decl, reading): (ProducerDecl, &Reading<'_>),
    cached: &Cached,
) -> Result<Option<BTreeSet<MemoField>>, Error> {
    let program = &pinned.core.program;
    let mut fields = BTreeSet::new();
    for w in cached.witnesses.iter() {
        fields.insert(MemoField::Witness {
            entity: w.entity,
            scope: w.scope,
            needed: w.needed.clone(),
        });
    }
    let mut own = ReadSession::default();
    record::direct(&mut own, pinned, decl, reading.rows)?;
    let own = own.finish();
    let relation_name = |kind| {
        program
            .parts()
            .relations
            .iter()
            .find(|r| r.kind().get() == kind)
            .map(|r| r.name())
            .ok_or(Error::Undeclared { name: decl.name() })
    };
    let mut named = BTreeMap::new();
    let mut whole = BTreeSet::new();
    let mut projections = BTreeMap::new();
    for stamp in cached.reads.recipes() {
        let name = stamp.name;
        if name != decl.name() {
            named.insert(name, Vec::new());
        }
        let child = producer(program, name).ok_or(Error::Undeclared { name })?;
        let mut footprint = ReadSession::default();
        record::direct(&mut footprint, pinned, child, None)?;
        for read in footprint.finish().reads() {
            projections.insert(read.clone(), name);
        }
    }
    for read in cached.reads.reads() {
        if own.reads().binary_search(read).is_ok() {
            continue;
        }
        let field = match read {
            Read::Resolution(name, selection) => MemoField::Resolution(*name, selection.clone()),
            Read::HeldName(id) => MemoField::HeldName(*id),
            Read::Row { row, aspects } => {
                let key = Read::Table {
                    table: row.table(),
                    aspects: aspects.clone(),
                };
                // The durable tail names a recipe. Prefer an exact projection,
                // then widen only within the same table. Empty means whole row.
                let Some(name) = projections.get(&key).copied().or_else(|| {
                    projections.iter().find_map(|(read, &name)| {
                        let Read::Table {
                            table,
                            aspects: held,
                        } = read
                        else {
                            return None;
                        };
                        let covers =
                            held.is_empty() || (!aspects.is_empty() && held.is_superset(aspects));
                        (*table == row.table() && covers).then_some(name)
                    })
                }) else {
                    return Ok(None);
                };
                named.entry(name).or_default().push(*row);
                continue;
            }
            Read::Table { .. } | Read::Relation { .. } => {
                let Some(name) = projections.get(read) else {
                    return Ok(None);
                };
                whole.insert(*name);
                continue;
            }
            Read::Output { producer, row, .. } => MemoField::Output(producer, *row),
            Read::Neighbours {
                relation,
                owner,
                incoming,
                limit,
            } => MemoField::Incident {
                relation: relation_name(*relation)?,
                owner: *owner,
                incoming: *incoming,
                limit: *limit,
            },
            Read::NeighbourBatch {
                relation,
                sources,
                incoming,
                ..
            } => {
                let relation = relation_name(*relation)?;
                for owner in sources {
                    fields.insert(MemoField::Incident {
                        relation,
                        owner: *owner,
                        incoming: *incoming,
                        limit: usize::MAX,
                    });
                }
                continue;
            }
            Read::Query {
                selector, operands, ..
            } => MemoField::Predicate(Probe::Query(selector), operands.clone()),
            Read::Area {
                index, operands, ..
            } => MemoField::Predicate(Probe::Spatial(index), operands.clone()),
            Read::Pairs { producer, operands } => {
                MemoField::Predicate(Probe::Pairs(producer), operands.clone())
            }
            Read::Coverage {
                partition: Some(_), ..
            } => continue,
            Read::Coverage {
                partition: None, ..
            }
            | Read::Index { .. } => return Ok(None),
        };
        fields.insert(field);
    }
    for producer in whole {
        fields.insert(MemoField::Reading {
            producer,
            relation: None,
            rows: None,
        });
    }
    for (producer, rows) in named {
        fields.insert(MemoField::Reading {
            producer,
            relation: None,
            rows: Some(rows),
        });
    }
    Ok(Some(fields))
}

pub(super) fn restore(
    pinned: &Pinned,
    (decl, reading): (ProducerDecl, &Reading<'_>),
    from: worth_id::CommitId,
    (value, inputs): (worth_value::Value, BTreeSet<Input>),
    fields: BTreeSet<MemoField>,
) -> Result<Option<Cached>, Error> {
    use std::sync::Arc;
    let mut session = worth_relational::ReadSession::default();
    super::record::direct(&mut session, pinned, decl, reading.rows)?;
    let mut witnesses = std::collections::BTreeSet::new();
    for field in fields {
        if let super::MemoField::Witness {
            entity,
            scope,
            needed,
        } = field
        {
            witnesses.insert(crate::memo::Witness {
                entity,
                scope,
                needed,
            });
        } else {
            super::record::lower(pinned, &mut session, &field)?;
        }
    }
    let cached = Cached {
        outside: Default::default(),
        publication: None,
        from,
        value: Arc::new(value),
        reads: Arc::new(session.finish()),
        witnesses: Arc::new(witnesses),
        inputs: Arc::new(inputs),
    };
    Ok((cached.units() <= 65536).then_some(cached))
}
