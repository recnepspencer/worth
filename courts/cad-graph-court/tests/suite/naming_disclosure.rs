//! What a name tells an audience once its holder is gone: a retired name
//! is seen only by whoever could see where its holder last stood, a name
//! whose live descendants are all withheld reads exactly as one never
//! born, and deleting a holder retires its name, so nothing resolves to
//! an entity that no longer exists.

use std::sync::Arc;

use cad_graph_court::READER;
use worth_id::EntityId;
use worth_relational::{
    Birth, EntityName, Error, NameInput, NameSelection, NameSpec, NamingBatch, OfEntity,
    ResolvedName, SplitPosture, MAIN,
};

use super::part_graph::{
    blank, named_part, part, root_of, Parts, ADMIN, HIDDEN, LINK, PARTS, SEEN,
};

fn spec(occurrence: &str) -> NameSpec {
    NameSpec::new(PARTS, occurrence.as_bytes())
}

fn resolve(
    parts: &Parts,
    who: EntityId,
    name: EntityName,
) -> Result<ResolvedName<EntityId>, Error> {
    parts
        .home
        .view(MAIN, who, None)
        .unwrap()
        .resolve(name, NameSelection::Exact)
}

fn verify(parts: &Parts, who: EntityId, name: EntityName) -> Result<EntityName, Error> {
    let view = parts.home.view(MAIN, who, None).unwrap();
    view.verify_name::<OfEntity>(name.id().to_bytes())
}

fn unknown<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(
        matches!(result, Err(Error::UnknownName(_))),
        "disclosed: {result:?}"
    );
}

/// Names a new part in `scope`, committed.
fn named_in(parts: &Parts, scope: worth_id::ScopeKey, key: &str) -> (EntityId, EntityName) {
    parts.act(|tx| {
        let holder = part(tx, scope)?;
        Ok((holder, tx.name_entity(holder, &spec(key))?.0))
    })
}

fn split_into(parts: &Parts, name: EntityName, holders: &[EntityId]) {
    let sides: Vec<(u64, EntityId)> = (0..).zip(holders.iter().copied()).collect();
    parts.act(|tx| {
        let mut batch = NamingBatch::<OfEntity>::new();
        batch.split(NameInput::Existing(name), SplitPosture::MintNew, &sides);
        tx.name(&batch).map(|_| ())
    });
}

#[test]
fn a_retired_name_whose_holder_the_reader_may_not_see_reads_as_unborn() {
    let parts = Parts::new(blank());
    let (_, name) = named_in(&parts, HIDDEN, "vent");
    parts.act(|tx| {
        let mut batch = NamingBatch::<OfEntity>::new();
        batch.retire(NameInput::Existing(name));
        tx.name(&batch).map(|_| ())
    });
    unknown(resolve(&parts, READER, name));
    unknown(verify(&parts, READER, name));
    assert!(matches!(
        resolve(&parts, ADMIN, name),
        Ok(ResolvedName::Retired { .. })
    ));
    assert_eq!(verify(&parts, ADMIN, name).unwrap(), name);
}

#[test]
fn a_name_whose_live_descendants_are_all_withheld_reads_as_unborn() {
    let parts = Parts::new(blank());
    let (_, seen) = named_in(&parts, SEEN, "rib");
    let (_, hidden) = named_in(&parts, HIDDEN, "web");
    let withheld = parts.act(|tx| Ok([part(tx, HIDDEN)?, part(tx, HIDDEN)?, part(tx, HIDDEN)?]));
    split_into(&parts, seen, &withheld[..2]);
    split_into(&parts, hidden, &withheld[2..]);
    unknown(resolve(&parts, READER, seen));
    unknown(resolve(&parts, READER, hidden));
    unknown(verify(&parts, READER, hidden));
    assert!(matches!(
        resolve(&parts, ADMIN, seen),
        Ok(ResolvedName::Ambiguous { candidates }) if candidates.len() == 2
    ));
    assert_eq!(
        resolve(&parts, ADMIN, hidden).unwrap(),
        ResolvedName::Exact(withheld[2])
    );
}

#[test]
fn deleting_a_named_part_retires_its_name_and_a_producer_stops_resolving_to_it() {
    let held = Arc::new(std::sync::Mutex::new(None::<EntityName>));
    let watched = held.clone();
    let parts = Parts::new(Arc::new(move |reads, label| {
        root_of(reads, label)?;
        let Some(name) = *watched.lock().unwrap() else {
            return Ok(0);
        };
        // A deleted holder is no longer placed with the label's assembly,
        // so its retirement cannot be shown disclosed with the label: the
        // producer resolves the name as one never born, and refuses it.
        Ok(match reads.resolve(name, NameSelection::Exact) {
            Ok(ResolvedName::Exact(_)) => 1,
            Ok(ResolvedName::Retired { .. }) => -1,
            Ok(_) => 0,
            Err(_) => -2,
        })
    }));
    let (entity, name, _) = parts.act(|tx| named_part(tx, &spec("boss")));
    *held.lock().unwrap() = Some(name);
    let label = parts.label(parts.parts(1)[0]);
    assert_eq!(parts.shown(label), 1);
    parts.act(|tx| tx.delete(entity));
    assert_eq!(
        parts.shown(label),
        -2,
        "the producer re-resolved, to nothing"
    );
    assert!(matches!(
        resolve(&parts, READER, name),
        Ok(ResolvedName::Retired { .. })
    ));
    let restored = parts.act(|tx| named_part(tx, &spec("boss")));
    assert_eq!(restored, (entity, name, Birth::Restored));
    assert_eq!(parts.shown(label), 1);
}

#[test]
fn removing_a_named_edge_retires_the_edges_name() {
    let parts = Parts::new(blank());
    let ends = parts.parts(2);
    let edge = worth_relational::RelationEdge::new(LINK, ends[0], ends[1]);
    let name = parts.act(|tx| {
        tx.relate(LINK, ends[0], ends[1])?;
        let mut batch = NamingBatch::<worth_relational::OfRelation>::new();
        batch.birth(edge, spec("seam"));
        Ok(tx.name(&batch)?[0][0])
    });
    parts.act(|tx| tx.unrelate(LINK, ends[0], ends[1]));
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.relation_name_of(edge).unwrap(), None);
    let resolved = view.resolve(name, NameSelection::Exact).unwrap();
    assert!(matches!(resolved, ResolvedName::Retired { .. }));
}
