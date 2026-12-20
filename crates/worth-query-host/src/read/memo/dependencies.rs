//! Validate the union at the caller's commit, independently of which
//! children remain resident. Diff once per distinct projection scope.
use super::{keys, Cached, Dependency, Error, MemoDisclosure, Pinned, Reading, Versions};
use crate::memo::Cell;
use std::collections::{BTreeMap, BTreeSet};
use worth_query_decl::ProducerDecl;
use worth_value::Value;

fn producer(pinned: &Pinned, name: &str) -> Option<ProducerDecl> {
    pinned
        .core
        .program
        .parts()
        .producers
        .iter()
        .find(|p| p.name() == name)
        .copied()
}

pub(super) fn valid(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    cached: &Cached,
    direct: Option<(ProducerDecl, &Reading<'_>)>,
) -> Result<bool, Error> {
    let commit = pinned.commit();
    if cached.from == commit || (direct.is_none() && cached.dependencies.is_empty()) {
        return Ok(true);
    }
    let base = Versions::fresh(cached.from);
    let mut changes = BTreeMap::new();
    let mut versions = |scope| -> Result<Option<std::sync::Arc<Versions>>, Error> {
        let advanced = match changes.entry(scope) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let Some(changed) = keys::changed_since(pinned, disclosure, cached.from, scope)?
                else {
                    return Ok(None);
                };
                entry.insert(std::sync::Arc::new(base.advanced(commit, &changed)))
            }
        };
        Ok(Some(advanced.clone()))
    };
    let mut readings = Vec::new();
    if let Some((decl, reading)) = direct {
        readings.push((decl, *reading));
    }
    for dep in &cached.dependencies {
        match dep {
            Dependency::Reading {
                producer: name,
                relation,
                rows,
            } => {
                let Some(decl) = producer(pinned, name) else {
                    return Ok(false);
                };
                readings.push((
                    decl,
                    Reading {
                        inputs: &[],
                        seed: 0,
                        relation: *relation,
                        rows: rows.as_deref(),
                    },
                ));
            }
            Dependency::Output(name, subject) => {
                let Some(advanced) = versions(None)? else {
                    return Ok(false);
                };
                let (_, aspect) = pinned.core.lowered.produced(name)?;
                if [aspect, worth_relational::PRESENCE]
                    .iter()
                    .any(|&id| advanced.cell(Cell::Field(*subject, id)) != cached.from)
                {
                    return Ok(false);
                }
            }
        }
    }
    for (decl, reading) in readings {
        if reading.rows == Some(&[]) {
            continue;
        }
        let Some(advanced) = versions(keys::projection(decl, &reading))? else {
            return Ok(false);
        };
        let key = |versions| {
            keys::footprint(
                pinned,
                decl,
                &reading,
                versions,
                keys::inputs(decl, &reading),
            )
            .map(|d| d.finish())
        };
        if key(&base)? != key(&advanced)? {
            return Ok(false);
        }
    }
    Ok(true)
}

// Store ordinary typed Home fields. The enclosing slot binds program,
// audience and epoch. Each child binds its own recipe version and schema.
pub(super) fn encode(
    pinned: &Pinned,
    deps: &BTreeSet<Dependency>,
    row: &mut Vec<Value>,
) -> Result<(), Error> {
    for dep in deps {
        let name = match dep {
            Dependency::Reading { producer, .. } | Dependency::Output(producer, _) => *producer,
        };
        let decl = producer(pinned, name).ok_or(Error::Undeclared { name })?;
        row.push(Value::Text(name.into()));
        row.push(Value::UInt(decl.version().into()));
        row.push(Value::UInt(decl.output().schema_digest()));
        match dep {
            Dependency::Output(_, id) => row.push(Value::Entity(*id)),
            Dependency::Reading { relation, rows, .. } => {
                row.push(Value::Text(relation.unwrap_or_default().into()));
                row.push(Value::Bool(rows.is_some()));
                row.extend(rows.iter().flatten().copied().map(Value::Entity));
            }
        }
    }
    Ok(())
}

pub(super) fn decode(pinned: &Pinned, mut tail: &[Value]) -> Option<BTreeSet<Dependency>> {
    let mut deps = BTreeSet::new();
    while !tail.is_empty() {
        let [Value::Text(name), Value::UInt(version), Value::UInt(schema), rest @ ..] = tail else {
            return None;
        };
        let decl = producer(pinned, name)?;
        if *version != u64::from(decl.version()) || *schema != decl.output().schema_digest() {
            return None;
        }
        let dep = match rest {
            [Value::Entity(id), remaining @ ..] if decl.is_required() => {
                tail = remaining;
                Dependency::Output(decl.name(), *id)
            }
            [Value::Text(relation), Value::Bool(named), remaining @ ..] => {
                let relation = if relation.is_empty() {
                    None
                } else {
                    Some(
                        pinned
                            .core
                            .program
                            .parts()
                            .relations
                            .iter()
                            .find(|r| r.name() == relation.as_ref())?
                            .name(),
                    )
                };
                tail = remaining;
                let mut rows = named.then(Vec::new);
                while let [Value::Entity(id), remaining @ ..] = tail {
                    rows.as_mut()?.push(*id);
                    tail = remaining;
                }
                Dependency::Reading {
                    producer: decl.name(),
                    relation,
                    rows,
                }
            }
            _ => return None,
        };
        deps.insert(dep);
    }
    Some(deps)
}
