//! Emitted names settle after every producer has its rows. A producer that
//! read a name before that must run again and see the settled one.
use super::*;
use std::sync::Mutex;
use worth_id::EntityId;
use worth_relational::{EntityName, NamingScheme};
use worth_value::InlineBytes;

const LABEL: TableId = TableId::new(51);
const MADE: SchemaAspectId = SchemaAspectId::new(51);
const NAMED: SchemaAspectId = SchemaAspectId::new(52);
const LABEL_OWNER: SchemaAspectId = SchemaAspectId::new(53);
const LABEL_VIA: u32 = 51;
const NAMES: u32 = 51;

/// The label read last, and the name it held then.
type Seen = Arc<Mutex<Option<(EntityId, Option<EntityName>)>>>;

/// Each member with a positive score emits one label, which only a score
/// of one names. `NAMED` on the label says whether it holds a name.
fn labels(staged: bool, terminal: Option<u16>, seen: &Seen) -> Schema {
    let seen = seen.clone();
    let make = DerivedDecl::tracked(MADE, |reads, id| {
        let score = reads.get(id, SCORE)?.unwrap().to_vec();
        if score != [Value::Int(0)] {
            let key = InlineBytes::default();
            let team = reads.follow(id, OWNER, 0)?.unwrap();
            let fields = vec![(LABEL_OWNER, vec![Value::Entity(team)])];
            reads.emit(LABEL, key.clone(), fields)?;
            if score == [Value::Int(1)] {
                let birth = InlineBytes::try_new(*b"first").unwrap();
                reads.emit_birth(LABEL, key, NAMES, birth)?;
            } else {
                reads.emit_retirement(LABEL, key)?;
            }
        }
        Ok(DerivedOutput::Inline(score))
    });
    let make = make.emits(LABEL).disclosed_emission(LABEL, LABEL_OWNER);
    let mut look = DerivedDecl::tracked(NAMED, move |reads, id| {
        let name = reads.name_of(id)?;
        *seen.lock().unwrap() = Some((id, name));
        Ok(DerivedOutput::Inline(vec![Value::Bool(name.is_some())]))
    });
    if staged {
        look = look.reads_indexes();
    }
    let vias = [VIA, LABEL_VIA].map(RelationKind::new).into_iter();
    members()
        .policy(vias.fold(RebacPolicy::new(), RebacPolicy::inherit_through))
        .table(LABEL)
        .naming(NamingScheme::new(NAMES))
        .relation(RelationDecl::new(LABEL_VIA, LABEL, TEAM).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ]))
        .disclosed_with(LABEL, TEAM, LABEL_VIA)
        .aspect(AspectDecl::field(LABEL_OWNER, LABEL, FieldPolicy::Open))
        .aspect(AspectDecl::field(MADE, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(NAMED, LABEL, FieldPolicy::Open))
        .derived(match terminal {
            Some(stage) => make.terminal_rows(stage),
            None => make,
        })
        .derived(look)
        .build()
        .unwrap()
}

#[test]
fn a_producer_that_reads_an_emitted_name_sees_the_settled_one() {
    for staged in [false, true] {
        let seen = Seen::default();
        let db = Race::new(labels(staged, None, &seen));
        let mut tx = db.begin(&db.genesis, 1);
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let members = [1, 0].map(|score| {
            let id = tx.create_child(MEMBER, team).unwrap();
            tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
            tx.put(id, SCORE, vec![Value::Int(score)]).unwrap();
            id
        });
        let mut root = db.publish(&db.genesis, &db.seal(tx), 1);
        let mut names = Vec::new();
        // Born, then taken over by the other member's label, then retired.
        for (lsn, scores) in [(2, [0, 1]), (3, [0, 2]), (4, [0, 0])] {
            let (label, name) = seen.lock().unwrap().take().unwrap();
            names.push(name);
            let mut tx = db.begin(&root, lsn);
            let shown = tx.get(label, NAMED).unwrap().unwrap();
            assert_eq!(shown.to_vec(), [Value::Bool(name.is_some())]);
            for (id, score) in members.into_iter().zip(scores) {
                tx.put(id, SCORE, vec![Value::Int(score)]).unwrap();
            }
            root = db.publish(&root, &db.seal(tx), lsn);
        }
        assert!(names[0].is_some());
        assert_eq!(names, [names[0], names[0], None]);
    }
}

/// The last stage a terminal writer can take has no stage after it.
#[test]
fn a_terminal_writer_at_the_last_stage_settles_its_names() {
    for stage in [0, u16::MAX - 1, u16::MAX] {
        let seen = Seen::default();
        let db = Race::new(labels(true, Some(stage), &seen));
        let mut tx = db.begin(&db.genesis, 1);
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let id = tx.create_child(MEMBER, team).unwrap();
        tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
        tx.put(id, SCORE, vec![Value::Int(1)]).unwrap();
        db.publish(&db.genesis, &db.seal(tx), 1);
        let (_, name) = seen.lock().unwrap().take().unwrap();
        assert!(name.is_some(), "stage {stage} left its label unnamed");
    }
}
