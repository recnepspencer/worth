//! A path rule decides on the field it compares, whatever its row's other
//! fields hold. A short fact beside a long field, and a long fact itself,
//! decide allow and deny exactly as in a row whose every field is short,
//! live and after a cold reopen.

use worth_authz::{
    Ability, Comparison, FieldPolicy, FieldRef, Hop, HopPredicate, PathRule, RebacPolicy,
    RelationKind, Rights,
};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{AspectDecl, RelationDecl, Schema, MAIN, SPILL_THRESHOLD_BYTES};
use worth_store::RamDisk;
use worth_value::{GraphLaw, Value};

use super::fixture::{admit, clock, open, NODE, SCOPE};

/// `[note: Text, rank: Int]`, both open to every reader.
const FACT: SchemaAspectId = SchemaAspectId::new(30);
/// Node -> node.
const LINK: u32 = 7;
const NOTE: u32 = 0;
const RANK: u32 = 1;
/// What a note a rule reads begins with.
const ESCALATED: &str = "escalated";

/// Whether a rule's hop compares the incident's rank or its note.
#[derive(Clone, Copy, Debug)]
enum Compared {
    Rank,
    Note,
}

fn predicate(compared: Compared) -> HopPredicate {
    match compared {
        Compared::Rank => {
            HopPredicate::new(FieldRef::new(FACT, RANK), Comparison::Ge, Value::Int(5))
        }
        Compared::Note => HopPredicate::new(
            FieldRef::new(FACT, NOTE),
            Comparison::StartsWith,
            Value::text(ESCALATED),
        ),
    }
}

/// A ticket linked to an incident the rule's hop admits, linked in turn to
/// a reader, is shown to (`allow`) or withheld from (otherwise) the reader.
fn schema(allow: bool, compared: Compared) -> Schema {
    let read = Rights::of(&[Ability::Read]);
    let rule = match allow {
        true => PathRule::allow(read),
        false => PathRule::deny(read),
    };
    let rule = rule
        .hop(Hop::out(RelationKind::new(LINK)).when(predicate(compared)))
        .hop(Hop::out(RelationKind::new(LINK)));
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(FACT, NODE, &[FieldPolicy::Open; 2]))
        .relation(RelationDecl::new(LINK, NODE, NODE).laws(&[GraphLaw::NoSelfEdge]))
        .policy(RebacPolicy::new().path(rule))
        .build()
        .unwrap()
}

/// A note of `length` bytes, escalated or not.
fn note(escalated: bool, length: usize) -> Value {
    let mut note = match escalated {
        true => ESCALATED.to_owned(),
        false => "routine".to_owned(),
    };
    note.push_str(&"-".repeat(length - note.len()));
    Value::text(note)
}

/// Whether the reader sees the ticket under the rule, live and after a
/// cold reopen, when the incident is escalated or not and its note is
/// `length` bytes long.
fn shown(allow: bool, compared: Compared, escalated: bool, length: usize) -> [bool; 2] {
    let (disk, time) = (RamDisk::new(), clock());
    let schema = schema(allow, compared);
    let home = open(&disk, schema.clone(), &time);
    let node = |home: &Home, fact: Vec<Value>| -> EntityId {
        home.act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, FACT, fact)?;
            Ok(node)
        })
        .unwrap()
        .0
    };
    let ticket = node(&home, vec![Value::text("ticket"), Value::Int(0)]);
    let rank = Value::Int(if escalated { 9 } else { 1 });
    let incident = node(&home, vec![note(escalated, length), rank]);
    let reader = node(&home, vec![Value::text("reader"), Value::Int(0)]);
    // Only an allowing rule shows the reader a row; a denying one withholds
    // a row its grant shows.
    let rows: &[Ability] = if allow { &[] } else { &[Ability::Read] };
    admit(&home, reader, SCOPE, rows);
    home.act(MAIN, |tx| {
        tx.relate(LINK, ticket, incident)?;
        tx.relate(LINK, incident, reader)
    })
    .unwrap();
    let sees = |home: &Home| {
        let view = home.view(MAIN, reader, None).unwrap();
        view.get(ticket, FACT).unwrap().is_some()
    };
    let live = sees(&home);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    [live, sees(&open(&disk, schema, &time))]
}

#[test]
fn a_short_policy_fact_beside_a_long_field_decides_as_beside_a_short_one() {
    for allow in [true, false] {
        for escalated in [true, false] {
            let expected = allow == escalated;
            let short = shown(allow, Compared::Rank, escalated, 64);
            let long = shown(allow, Compared::Rank, escalated, SPILL_THRESHOLD_BYTES);
            assert_eq!(short, [expected; 2], "allow {allow}, escalated {escalated}");
            assert_eq!(long, short, "allow {allow}, escalated {escalated}");
        }
    }
}

#[test]
fn a_long_policy_fact_decides_as_its_short_twin() {
    for allow in [true, false] {
        for escalated in [true, false] {
            let expected = allow == escalated;
            let short = shown(allow, Compared::Note, escalated, 64);
            let long = shown(allow, Compared::Note, escalated, SPILL_THRESHOLD_BYTES);
            assert_eq!(short, [expected; 2], "allow {allow}, escalated {escalated}");
            assert_eq!(long, short, "allow {allow}, escalated {escalated}");
        }
    }
}
