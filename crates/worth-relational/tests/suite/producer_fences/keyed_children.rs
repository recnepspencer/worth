//! Keyed children of a graph rebuilt from rows alone: nothing remembers
//! which rows the lost children had settled except the rows' owner.
use super::*;
use std::collections::BTreeSet;
use worth_relational::{CausalBudget, DerivedReads, ReadView, Unproduced};
use worth_value::InlineBytes;

const FIT: TableId = TableId::new(81);
/// The parts a part settles one row each with, itself apart.
const PARTNERS: SchemaAspectId = SchemaAspectId::new(80);
const FITTED: SchemaAspectId = SchemaAspectId::new(82);
const LOAD: SchemaAspectId = SchemaAspectId::new(83);

const PLACE: ScopeKey = ScopeKey::__from_raw_storage(1);

fn fits() -> Schema {
    fits_with(|_, _| Ok(()))
}

/// The same, whose root also runs `extra`.
fn fits_with(
    extra: impl Fn(&mut DerivedReads<'_, '_>, EntityId) -> Result<(), Unproduced>
        + Send
        + Sync
        + 'static,
) -> Schema {
    let spawn = DerivedDecl::tracked(FITTED, move |reads, part| {
        extra(reads, part)?;
        let partners = reads.get(part, PARTNERS)?;
        for (at, partner) in partners.iter().flat_map(|p| p.iter().enumerate()) {
            if *partner == Value::Entity(part) {
                continue;
            }
            let key = InlineBytes::try_new([at as u8]).unwrap();
            reads.spawn_child(key.clone(), key)?;
        }
        Ok(DerivedOutput::Absent)
    })
    .with_children(|reads, part, _, at| {
        let partners = reads.get(part, PARTNERS)?.unwrap();
        let Value::Entity(partner) = partners[usize::from(at[0])] else {
            panic!("a partner is an entity")
        };
        let weight = reads.get(partner, SCORE)?.unwrap().to_vec();
        let key = InlineBytes::try_new(partner.slot().to_le_bytes()).unwrap();
        reads.emit_witnessed(FIT, key, vec![(LOAD, weight)], BTreeSet::from([partner]))?;
        Ok(DerivedOutput::Absent)
    });
    members()
        .table(FIT)
        .aspect(AspectDecl::fields(
            PARTNERS,
            MEMBER,
            &[FieldPolicy::Open; 2],
        ))
        .aspect(AspectDecl::field(FITTED, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(LOAD, FIT, FieldPolicy::Open))
        .derived(spawn.emits(FIT).witnessed_rows())
        .build()
        .unwrap()
}

/// An anchor settled with two partners, on a root whose graph is lost.
fn forgotten() -> (Race, Arc<DbRoot>, [EntityId; 3]) {
    let db = Race::new(fits());
    let mut parts = [ACTOR; 3];
    let root = db.seeded(PLACE, |tx| {
        let team = tx.create_owner(TEAM, PLACE).unwrap();
        for (part, weight) in parts.iter_mut().zip(5..) {
            *part = tx.create_child(MEMBER, team).unwrap();
            tx.put(*part, OWNER, vec![Value::Entity(team)]).unwrap();
            tx.put(*part, SCORE, vec![Value::Int(weight)]).unwrap();
        }
        let partners = parts[1..].iter().map(|&p| Value::Entity(p)).collect();
        tx.put(parts[0], PARTNERS, partners).unwrap();
    });
    assert_eq!(loads(&db, &root).len(), 2);
    let mut lost = (*root).clone();
    lost.derived = Default::default();
    (db, Arc::new(lost), parts)
}

fn view(db: &Race, root: &Arc<DbRoot>) -> ReadView {
    ReadView::at(db.schema.clone(), root.clone(), actor().unwrap(), None).unwrap()
}

fn loads(db: &Race, root: &Arc<DbRoot>) -> Vec<EntityId> {
    view(db, root).entities(FIT, None).unwrap()
}

#[test]
fn a_rebuilt_anchor_retires_the_rows_its_lost_children_settled() {
    let (db, root, [anchor, _, kept]) = forgotten();
    let before = loads(&db, &root);
    let mut tx = db.begin(&root, 2);
    tx.put(
        anchor,
        PARTNERS,
        vec![Value::Entity(anchor), Value::Entity(kept)],
    )
    .unwrap();
    let root = db.publish(&root, &db.seal(tx), 2);
    let after = loads(&db, &root);
    assert_eq!(after.len(), 1, "the dropped partner's row outlived it");
    assert!(before.contains(&after[0]), "the kept partner's row stands");
    let mut tx = db.begin(&root, 3);
    tx.remove(anchor, PARTNERS).unwrap();
    let root = db.publish(&root, &db.seal(tx), 3);
    assert!(loads(&db, &root).is_empty());
}

#[test]
fn a_rebuilt_graph_explains_a_settled_row_through_its_child() {
    let (db, root, [anchor, first, second]) = forgotten();
    let budget = CausalBudget {
        max_depth: 8,
        max_nodes: 64,
    };
    let view = view(&db, &root);
    let mut weighed = BTreeSet::new();
    for row in loads(&db, &root) {
        let tree = view.why_derived(row, LOAD, budget).unwrap().unwrap();
        let inputs: BTreeSet<_> = tree.edges.iter().map(|(_, input)| *input).collect();
        assert!(inputs.contains(&(anchor, PARTNERS)), "{inputs:?}");
        weighed.extend(inputs.into_iter().filter(|(_, field)| *field == SCORE));
    }
    assert_eq!(weighed, BTreeSet::from([(first, SCORE), (second, SCORE)]));
}

/// Nothing would store a row its root emitted beside its children's, nor
/// retire it, so the commit refuses even where the callback goes on.
#[test]
fn a_producer_with_keyed_children_refuses_a_row_its_root_emits() {
    for swallowed in [false, true] {
        let db = Race::new(fits_with(move |reads, _| {
            let load = vec![(LOAD, vec![Value::Int(1)])];
            let key = InlineBytes::default();
            let emitted = reads.emit_witnessed(FIT, key, load, BTreeSet::new());
            if swallowed {
                return Ok(());
            }
            emitted
        }));
        let mut tx = db.begin(&db.genesis, 1);
        let team = tx.create_owner(TEAM, PLACE).unwrap();
        let part = tx.create_child(MEMBER, team).unwrap();
        tx.put(part, OWNER, vec![Value::Entity(team)]).unwrap();
        tx.put(part, SCORE, vec![Value::Int(5)]).unwrap();
        let sealed = Prepared::seal_tx(
            tx,
            None,
            None,
            ExecutionRequestPolicy::Serial,
            db.store.blobs(),
            &|| Ok(worth_value::Timestamp::UNIX_EPOCH),
        );
        let refused = sealed.map(drop);
        assert!(
            matches!(refused, Err(Error::Producer(_))),
            "a root's row was accepted: {refused:?}"
        );
    }
}
