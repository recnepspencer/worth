//! An earlier answer is taken up only with all it rested on. One the head
//! was opened with can lack part of that: what a terminal producer read of
//! the head before it, or every read of an output held for its readers.
use super::reused_scaling::{labelled, labels, Runs, World, LABEL, LABEL_AT, LABEL_OWNER};
use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;
use worth_relational::{aspect_key, cell};
use worth_value::InlineBytes;

const ECHO: SchemaAspectId = SchemaAspectId::new(63);
const SEEN: SchemaAspectId = SchemaAspectId::new(64);
const LINK: SchemaAspectId = SchemaAspectId::new(65);

/// Where each label last echoed that it was.
type Echoes = Arc<Mutex<BTreeMap<EntityId, Value>>>;

/// Writes `field` of `id` again as the head holds it, as a merge does with
/// what both sides wrote alike.
fn restamp(tx: &mut Tx, id: EntityId, field: SchemaAspectId, value: Value) {
    let placed = tx.branch_draft().base().placement(id).unwrap().unwrap();
    let key = aspect_key(placed, id, field);
    tx.edit_draft().restamp(key, cell(vec![value])).unwrap();
}

fn one(tx: &mut Tx, id: EntityId, field: SchemaAspectId) -> Value {
    tx.get(id, field).unwrap().unwrap().to_vec().remove(0)
}

#[test]
fn a_restamped_input_is_answered_from_the_row_the_opening_head_left() {
    let runs = Runs::default();
    let w = World::new(labelled(&runs), runs, 1);
    let member = w.members[0];
    let mut edit = w.db.begin(&w.base, 2);
    edit.put(member, SCORE, vec![Value::Int(7)]).unwrap();
    let head = w.db.publish(&w.base, &w.db.seal(edit), 2);
    assert_eq!(
        one(&mut w.db.begin(&head, 9), member, WINNER),
        Value::Int(1)
    );

    let mut tx = w.db.begin(&head, 3);
    restamp(&mut tx, member, SCORE, Value::Int(7));
    let landed = w.db.publish(&head, &w.db.seal(tx), 3);
    let mut tx = w.db.begin(&landed, 9);
    assert_eq!(one(&mut tx, member, WINNER), Value::Int(7));
}

/// Each member emits a label at its score. The label echoes where it is, and
/// a member shows in `SEEN` what the label its `LINK` names echoes.
fn echoed(ranked: bool, echoes: &Echoes) -> Schema {
    let echoes = echoes.clone();
    let label = DerivedDecl::tracked(WINNER, |reads, id| {
        let at = reads.get(id, SCORE)?.unwrap().to_vec();
        let team = reads.follow(id, OWNER, 0)?.unwrap();
        let fields = vec![
            (LABEL_OWNER, vec![Value::Entity(team)]),
            (LABEL_AT, at.clone()),
        ];
        reads.emit(LABEL, InlineBytes::default(), fields)?;
        Ok(DerivedOutput::Inline(at))
    });
    let echo = DerivedDecl::tracked(ECHO, move |reads, id| {
        let at = reads.get(id, LABEL_AT)?.unwrap().to_vec();
        echoes.lock().unwrap().insert(id, at[0].clone());
        Ok(DerivedOutput::Inline(at))
    });
    let seen = DerivedDecl::tracked(SEEN, |reads, id| {
        reads.get(id, RANK)?;
        let Some(linked) = reads.follow(id, LINK, 0)? else {
            return Ok(DerivedOutput::Absent);
        };
        let echo = reads.get(linked, ECHO)?;
        Ok(echo.map_or(DerivedOutput::Absent, |echo| {
            DerivedOutput::Inline(echo.to_vec())
        }))
    });
    let mut schema = labels();
    if ranked {
        let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
        schema = schema.aspect(field).derived(posting);
    }
    schema
        .aspect(AspectDecl::field(ECHO, LABEL, FieldPolicy::Open))
        .aspect(AspectDecl::field(SEEN, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(LINK, MEMBER, FieldPolicy::Open))
        .derived(label.emits(LABEL).disclosed_emission(LABEL, LABEL_OWNER))
        .derived(echo)
        .derived(seen.observes(Observed::Aspect(ECHO), Reach::Settled))
        .build()
        .unwrap()
}

#[test]
fn an_output_held_for_its_reader_alone_is_worked_out_when_an_emission_reaches_it() {
    for ranked in [false, true] {
        let echoes = Echoes::default();
        let w = World::new(echoed(ranked, &echoes), Runs::default(), 2);
        let [source, reader] = w.members[..] else {
            panic!("two members")
        };
        let mut tx = w.db.begin(&w.base, 2);
        tx.put(source, SCORE, vec![Value::Int(5)]).unwrap();
        let root = w.db.publish(&w.base, &w.db.seal(tx), 2);
        let echoed = echoes.lock().unwrap().clone();
        let mut labels = echoed.into_iter().filter(|(_, at)| *at == Value::Int(5));
        let (label, _) = labels.next().unwrap();
        let mut tx = w.db.begin(&root, 3);
        tx.put(reader, LINK, vec![Value::Entity(label)]).unwrap();
        let root = w.db.publish(&root, &w.db.seal(tx), 3);

        // The reader opens beside the label's echo. Only the emission says
        // the echo itself is to be worked out.
        let mut tx = w.db.begin(&root, 4);
        restamp(&mut tx, reader, RANK, Value::UInt(1));
        tx.put(source, SCORE, vec![Value::Int(6)]).unwrap();
        let root = w.db.publish(&root, &w.db.seal(tx), 4);
        let mut tx = w.db.begin(&root, 9);
        let shown = (one(&mut tx, label, ECHO), one(&mut tx, reader, SEEN));
        assert_eq!(shown, (Value::Int(6), Value::Int(6)), "ranked: {ranked}");
    }
}
