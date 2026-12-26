//! Validate the union at the caller's commit, independently of which
//! children remain resident. Diff once per distinct projection scope.
use super::{keys, Dependency, Error, MemoDisclosure, Pinned, Reading, Versions};
use crate::memo::{stored::producer, Cell, Selector};
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_query_decl::ProducerDecl;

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
    (from, deps): (worth_id::CommitId, &std::collections::BTreeSet<Dependency>),
    direct: Option<(ProducerDecl, &Reading<'_>)>,
) -> Result<bool, Error> {
    let commit = disclosure.commit();
    if from == commit || (direct.is_none() && deps.is_empty()) {
        return Ok(true);
    }
    let base = Versions::fresh(from);
    let mut compared = BTreeMap::new();
    let mut versions = |scope| -> Result<Option<Arc<Versions>>, Error> {
        if let Some(versions) = compared.get(&scope) {
            return Ok(Some(Arc::clone(versions)));
        }
        let Some(versions) = versions_since(pinned, disclosure, from, scope)? else {
            return Ok(None);
        };
        compared.insert(scope, Arc::clone(&versions));
        Ok(Some(versions))
    };
    // Open the old disclosure once, only for reads compared directly.
    let prior = std::cell::OnceCell::new();
    let previous = || {
        prior
            .get_or_init(|| keys::previous_disclosure(pinned, disclosure, from))
            .as_ref()
            .map(Option::as_ref)
            .map_err(Clone::clone)
    };
    let mut readings = Vec::new();
    if let Some((decl, reading)) = direct {
        readings.push((decl, *reading));
    }
    let mut predicates = BTreeMap::<Selector, Vec<&[u8]>>::new();
    for dep in deps {
        match dep {
            // Judged at the head, whichever commit the answer is of.
            Dependency::Witness { .. } => {}
            Dependency::Resolution(name, selection) => {
                let Some(old) = previous()? else {
                    return Ok(false);
                };
                if !old
                    .view
                    .same_resolution(&disclosure.view, *name, selection)?
                {
                    return Ok(false);
                }
            }
            Dependency::HeldName(id) => {
                let Some(old) = previous()? else {
                    return Ok(false);
                };
                if old.view.name_of(*id)? != disclosure.view.name_of(*id)? {
                    return Ok(false);
                }
            }
            Dependency::Incident {
                relation,
                owner,
                incoming,
                limit,
            } => {
                // Compare the two disclosed, ordered prefixes. This includes
                // deletions and endpoint visibility, without projecting fields.
                let Some(old) = previous()? else {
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
                let Some(decl) = producer(&pinned.core.program, name) else {
                    return Ok(false);
                };
                readings.push((
                    decl,
                    Reading {
                        nested_trace: false,
                        output: None,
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
                    .any(|&id| advanced.cell(Cell::Field(*subject, id)) != from)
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
    super::predicates::valid(pinned, disclosure, from, predicates)
}
