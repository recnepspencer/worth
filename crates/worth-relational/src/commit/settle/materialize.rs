use crate::commit::{emissions, Tx};
use crate::constraints::{check_shape, move_claims, sync_isolated_refs, Held, Observation};
use crate::derived::{signal, DerivedState};
use crate::rows::{aspect_key, locate, Scope};
use crate::schema::ProducerFailure;
use crate::Error;
use std::cell::RefCell;
use worth_authz::{Audience, Authorizer, Disclosure, RowRef};
use worth_id::{EntityId, SchemaAspectId};
use worth_signal::NodeId;

/// Writes each settled output that differs from its row, or removes the
/// row of an output that produces none. The
/// unique claims the outputs move are moved together, every release before
/// any claim ([`move_claims`]), so outputs exchanging values in one commit
/// never collide. A producer refusal refuses the commit (a preview, only
/// where its reader observes the output). Nothing is stored here: a long
/// field is already its reference, and sealing stores its bytes.
pub(super) fn materialize(
    tx: &mut Tx,
    state: &mut DerivedState,
    settled: &[NodeId],
    names: &mut emissions::Pending,
    canonical: bool,
    work: &worth_exec::Work,
) -> Result<(), Error> {
    let mut outputs = Vec::with_capacity(settled.len());
    let schema = tx.schema.clone();
    let mut waiting = settled.to_vec();
    while !waiting.is_empty() {
        let mut later = Vec::new();
        let mut ranked = Vec::new();
        for node in &waiting {
            let Some(target) = state.target_of(*node) else {
                continue;
            };
            let (decl, entity) = (target.0, target.1);
            // Another set of the wave may still take over a row or its root.
            if names.leaving(tx, entity)? {
                later.push(*node);
                continue;
            }
            let produced = state.graph.peek(*node).map_err(signal)?;
            let failed = produced.as_ref().is_none_or(|result| result.is_err());
            let declared = schema.numbered(decl)?;
            let aspect = declared.output;
            // Successful witnessed emissions must settle and retract against
            // the candidate. A join subject may exist on only one head, and
            // each output is disclosed by its own witnesses at read time.
            if (failed || (declared.keyed() && !declared.witnessed))
                && let Some(observes) = &tx.previewer
                && !observes(entity, Observation::Field(aspect, Some(&tx.rows)))?
            {
                continue;
            }
            let result =
                produced.ok_or_else(|| Error::Producer("a settled output is missing".into()))?;
            let (output, emitted) = match result.as_ref() {
                Ok(value) => value,
                Err(error) => {
                    let refusal = match error {
                        ProducerFailure::ReachIncomplete(reach, limit) => Error::ReachIncomplete {
                            reach,
                            limit: *limit,
                        },
                        ProducerFailure::Stopped(stop) => return Err(Error::Exec(*stop)),
                        ProducerFailure::Order(reason) => Error::Producer((*reason).into()),
                        ProducerFailure::Undisclosed => Error::ReleaseUnavailable,
                        ProducerFailure::Defect(defect) => Error::ProducerDefect {
                            output: aspect,
                            subject: entity,
                            defect: *defect,
                        },
                        ProducerFailure::Store(fault) => Error::Store((**fault).clone()),
                        ProducerFailure::Refused(reason) => Error::Producer(reason.clone()),
                    };
                    names
                        .cohort
                        .refuse(entity.table(), entity, aspect, "", refusal);
                    continue;
                }
            };
            let Some(placement) = locate(&mut tx.rows, entity)? else {
                continue;
            };
            if target.is_child() {
                let emitted = emitted.clone();
                let prev = state.swap_prior_rows(target, emitted.rows.clone())?;
                let gone = emissions::witnessed::materialize_child(
                    tx, declared, entity, &prev, &emitted, names,
                )?;
                if canonical
                    && gone != 0
                    && let Some(hook) = &declared.on_retract
                {
                    hook(gone);
                }
                continue;
            }
            // A rank posting belongs only to the graph's produced-key index.
            if state
                .output_of(*node)
                .is_some_and(|key| key.scope() == Scope::Volatile)
            {
                continue;
            }
            if declared.references() {
                if let Some(batch) = names.cohort.collect(
                    tx,
                    entity,
                    declared,
                    placement,
                    (output.cell().cloned(), emitted.clone()),
                )? {
                    ranked.push(batch);
                } else {
                    names.outputs.insert(aspect);
                }
                continue;
            }
            if declared.keyed() && declared.occupancy.is_none() && !declared.has_children() {
                emissions::materialize(tx, declared, entity, placement, emitted, names)?;
            }
            outputs.push((entity, placement, aspect, output.cell().cloned()));
        }
        names.write_batches(tx, ranked, &mut outputs, work)?;
        if later.len() == waiting.len() {
            break;
        }
        waiting = later;
    }
    emissions::erase_unclaimed(tx, names)?;
    names.cohort.bind(tx, work)?;
    publish_outputs(tx, outputs)
}

/// Scalar images accompanying a complete set follow exactly the same
/// release, uniqueness and isolated-reference rules as ordinary outputs.
pub(in crate::commit) fn publish_outputs(tx: &mut Tx, outputs: Vec<Held>) -> Result<(), Error> {
    let (mut released, mut taken) = (Vec::new(), Vec::new());
    let mut rows = Vec::with_capacity(outputs.len());
    for (entity, placement, aspect, after) in outputs {
        let key = aspect_key(placement, entity, aspect);
        let current = tx.rows.get(&key)?;
        // An output is compared as stored, so a long field equal to the
        // row's is never rewritten, whether or not either holds its bytes.
        if after == current {
            continue;
        }
        if let Some(fields) = &after {
            check_shape(&tx.schema, entity, aspect, fields)?;
        }
        tx.note_endpoints(aspect);
        if !tx.schema.unique().is_empty() && !tx.schema.emitted(entity.table()) {
            released.push((entity, placement, aspect, current.clone()));
            taken.push((entity, placement, aspect, after.clone()));
        }
        rows.push((key, current, after));
    }
    let observes = tx.previewer.as_ref();
    move_claims(&tx.schema, &mut tx.rows, (&released, &taken), observes)?;
    for (key, before, after) in rows {
        if locate(&mut tx.rows, key.entity())?.is_none() {
            continue;
        }
        sync_isolated_refs(
            &tx.schema,
            &mut tx.rows,
            key.entity(),
            key.aspect(),
            (before.as_ref(), after.as_ref()),
        )?;
        match after {
            Some(after) => tx.rows.put(key, after)?,
            None => tx.rows.delete(key)?,
        }
    }
    Ok(())
}

/// The edit cannot grant itself sight of the output, or carry a diagnostic
/// out of a scope it just left. Check the head and the proposed placement.
pub(in crate::commit) fn observes_output(
    tx: &mut Tx,
    actor: Audience,
    entity: EntityId,
    aspect: SchemaAspectId,
) -> Result<bool, Error> {
    let old = tx.committed_placement(entity)?;
    let Some(at) = locate(&mut tx.rows, entity)? else {
        return Ok(false);
    };
    let shape = tx.schema.aspect(aspect)?.shape();
    let policy = tx.schema.policy().clone();
    let rows = RefCell::new(tx.rows.fork());
    let result = tx.with_auth_facts(|facts| {
        let allows = |reader: &Disclosure<'_>, scope| {
            Observation::allows_field(reader, RowRef::new(entity, scope), &shape)
        };
        let opening = Disclosure::at_head(Authorizer::new(facts, &policy).access(actor)?);
        if let Some(old) = old
            && old.scope != at.scope
            && !allows(&opening, old.scope)?
        {
            return Ok(false);
        }
        if !allows(&opening, at.scope)? {
            return Ok(false);
        }
        let landed = facts.with_branch(&rows);
        let decision = (|| {
            let reader = Disclosure::at_head(Authorizer::new(&landed, &policy).access(actor)?);
            allows(&reader, at.scope)
        })();
        landed.settle().and(decision)
    });
    tx.rows.adopt(rows.into_inner().into_reads());
    result?
}
