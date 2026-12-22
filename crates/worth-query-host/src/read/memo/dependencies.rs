//! Validate the union at the caller's commit, independently of which
//! children remain resident. Diff once per distinct projection scope.
use super::{keys, Cached, Dependency, Error, MemoDisclosure, Pinned, Reading, Versions};
use crate::memo::{Cell, Selector};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_query_decl::ProducerDecl;
use worth_value::{InlineBytes, Value};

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

/// The versions at the caller's commit of what an answer computed at
/// `from` read. An unpublished head shares its comparison with nobody.
fn versions_since(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: worth_id::CommitId,
    scope: keys::Projection,
) -> Result<Option<Arc<Versions>>, Error> {
    let to = disclosure.commit();
    let mut changed_since = |from| keys::changed_since(pinned, disclosure, from, scope);
    if pinned.is_attempt() {
        let changed = changed_since(from)?;
        return Ok(changed.map(|c| Arc::new(Versions::fresh(from).advanced(to, &c))));
    }
    let audience = keys::audience(pinned, disclosure, scope);
    (pinned.core.footprints.lock()?).between(audience, (from, to), &mut changed_since)
}

pub(super) fn valid(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    cached: &Cached,
    direct: Option<(ProducerDecl, &Reading<'_>)>,
) -> Result<bool, Error> {
    let commit = disclosure.commit();
    if cached.from == commit || (direct.is_none() && cached.dependencies.is_empty()) {
        return Ok(true);
    }
    let base = Versions::fresh(cached.from);
    let mut compared = BTreeMap::new();
    let mut versions = |scope| -> Result<Option<Arc<Versions>>, Error> {
        if let Some(versions) = compared.get(&scope) {
            return Ok(Some(Arc::clone(versions)));
        }
        let Some(versions) = versions_since(pinned, disclosure, cached.from, scope)? else {
            return Ok(None);
        };
        compared.insert(scope, Arc::clone(&versions));
        Ok(Some(versions))
    };
    let mut previous = None;
    let mut readings = Vec::new();
    if let Some((decl, reading)) = direct {
        readings.push((decl, *reading));
    }
    let mut predicates = BTreeMap::<Selector, Vec<&[u8]>>::new();
    for dep in &cached.dependencies {
        match dep {
            Dependency::Incident {
                relation,
                owner,
                incoming,
                limit,
            } => {
                // Compare the two disclosed, ordered prefixes. This includes
                // deletions and endpoint visibility, without projecting fields.
                if previous.is_none() {
                    previous = keys::previous(pinned, disclosure, cached.from)?;
                }
                let Some(old) = &previous else {
                    return Ok(false);
                };
                let direction = if *incoming {
                    worth_relational::WalkDirection::In
                } else {
                    worth_relational::WalkDirection::Out
                };
                let route = (pinned.core.lowered.relation(relation)?, direction);
                if old.view.adjacent(route, *owner, *limit)?.steps()
                    != disclosure.view.adjacent(route, *owner, *limit)?.steps()
                {
                    return Ok(false);
                }
            }
            Dependency::Predicate(selector, bytes) => {
                predicates.entry(*selector).or_default().push(bytes);
            }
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
                        queries: false,
                        dynamic: false,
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
    super::predicates::valid(pinned, disclosure, cached.from, predicates)
}

// Store ordinary typed Home fields. The enclosing slot binds program,
// audience and epoch. Each child binds its own recipe version and schema.
pub(super) fn encode(
    pinned: &Pinned,
    deps: &BTreeSet<Dependency>,
    row: &mut Vec<Value>,
) -> Result<(), Error> {
    for dep in deps {
        let mut bind = |name: &'static str| -> Result<(), Error> {
            let decl = producer(pinned, name).ok_or(Error::Undeclared { name })?;
            row.push(Value::Text(name.into()));
            row.push(Value::UInt(decl.version().into()));
            row.push(Value::UInt(decl.output().schema_digest()));
            Ok(())
        };
        match dep {
            Dependency::Incident {
                relation,
                owner,
                incoming,
                limit,
            } => {
                row.extend([
                    Value::UInt(worth_id::usize_to_u64(*limit)),
                    Value::Text((*relation).into()),
                    Value::Entity(*owner),
                    Value::Bool(*incoming),
                ]);
            }
            Dependency::Output(name, id) => {
                bind(name)?;
                row.push(Value::Entity(*id));
            }
            Dependency::Reading {
                producer,
                relation,
                rows,
            } => {
                bind(producer)?;
                row.push(Value::Text(relation.unwrap_or_default().into()));
                row.push(Value::Bool(rows.is_some()));
                row.extend(rows.iter().flatten().copied().map(Value::Entity));
            }
            Dependency::Predicate(selector, bytes) => {
                let (spatial, name) = match selector {
                    Selector::Spatial(name) => (true, *name),
                    Selector::Query(name) => (false, *name),
                };
                row.push(Value::Bool(spatial));
                row.push(Value::Text(name.into()));
                row.push(Value::Bytes(InlineBytes::try_new(bytes.clone())?));
            }
        }
    }
    Ok(())
}

pub(super) fn decode(pinned: &Pinned, mut tail: &[Value]) -> Option<BTreeSet<Dependency>> {
    let mut deps = BTreeSet::new();
    while !tail.is_empty() {
        if let [Value::UInt(limit), Value::Text(name), Value::Entity(owner), Value::Bool(incoming), rest @ ..] =
            tail
        {
            let relation = pinned
                .core
                .program
                .parts()
                .relations
                .iter()
                .find(|r| r.name() == name.as_ref())?
                .name();
            deps.insert(Dependency::Incident {
                relation,
                owner: *owner,
                incoming: *incoming,
                limit: usize::try_from(*limit).ok()?,
            });
            tail = rest;
            continue;
        }
        if let [Value::Bool(spatial), Value::Text(name), Value::Bytes(bytes), rest @ ..] = tail {
            let program = &pinned.core.program;
            let selector = if *spatial {
                Selector::Spatial(
                    program
                        .indexes()
                        .iter()
                        .find(|i| i.name() == name.as_ref())?
                        .name(),
                )
            } else {
                Selector::Query(
                    program
                        .parts()
                        .queries
                        .iter()
                        .find(|q| q.name() == name.as_ref())?
                        .name(),
                )
            };
            deps.insert(Dependency::Predicate(selector, bytes.as_bytes().to_vec()));
            tail = rest;
            continue;
        }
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
