//! Derived outputs that read other derived outputs settle in one pass: each
//! output's node produces its row, so a chain of any length under one
//! declaration settles in the commit that changed its head, a cycle through
//! outputs refuses the commit and leaves the branch as it was, and a field
//! no output reads wakes nothing however many fields the schema declares.

use std::sync::Arc;

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Error, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::classes::Class;
use super::fixture::{clock, open, SCOPE};

const CHAIN: TableId = TableId::new(30);
/// The input each link adds.
const VALUE: SchemaAspectId = SchemaAspectId::new(1);
/// The link before this one, if any.
const PREVIOUS: SchemaAspectId = SchemaAspectId::new(2);
/// Derived: this link's value plus the previous link's total.
const TOTAL: SchemaAspectId = SchemaAspectId::new(3);

/// Every link of a chain is disclosed with the chain's one owner.
const LINKED: Class = Class {
    child: CHAIN,
    owner: TableId::new(36),
    via: 36,
};

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn int_of(fields: Option<&[Value]>) -> i64 {
    match fields.and_then(|fields| fields.first()) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

fn chain_home() -> Home {
    let open_field = [FieldPolicy::Open];
    let schema = Schema::builder()
        .table(CHAIN)
        .table(LINKED.owner)
        .policy(LINKED.inherited(RebacPolicy::new()));
    let schema = LINKED
        .declare(schema)
        .aspect(AspectDecl::fields(VALUE, CHAIN, &open_field))
        .aspect(AspectDecl::fields(PREVIOUS, CHAIN, &open_field))
        .aspect(AspectDecl::fields(TOTAL, CHAIN, &open_field))
        .derived(DerivedDecl::tracked(TOTAL, |reads, entity| {
            let value = int_of(reads.get(entity, VALUE)?.as_deref());
            let before = match reads.follow(entity, PREVIOUS, 0)? {
                Some(previous) => int_of(reads.get(previous, TOTAL)?.as_deref()),
                None => 0,
            };
            Ok(DerivedOutput::Inline(int(value + before)))
        }))
        .build()
        .expect("the chain schema is valid");
    open(&RamDisk::new(), schema, &clock())
}

/// Creates `links` links, each adding 1 and reading the one before.
fn chain(home: &Home, links: usize) -> Vec<EntityId> {
    home.act(MAIN, |tx| {
        let mut made: Vec<EntityId> = Vec::with_capacity(links);
        for _ in 0..links {
            let link = LINKED.create(tx, 0, SCOPE)?;
            tx.put(link, VALUE, int(1))?;
            if let Some(previous) = made.last() {
                tx.put(link, PREVIOUS, vec![Value::Entity(*previous)])?;
            }
            made.push(link);
        }
        Ok(made)
    })
    .expect("the chain commits")
    .0
}

fn total(home: &Home, link: EntityId) -> i64 {
    home.act(MAIN, |tx| tx.get(link, TOTAL))
        .expect("reads")
        .0
        .map_or(0, |fields| int_of(Some(&fields)))
}

#[test]
fn a_chain_explains_and_predicts_the_same_two_hops_across_rows() {
    let home = chain_home();
    let links = chain(&home, 3);
    let who = super::fixture::principal(1);
    super::fixture::admit(&home, who, SCOPE, &[worth_authz::Ability::Read]);
    let view = home.view(MAIN, who, None).unwrap();
    let budget = worth_relational::CausalBudget {
        max_depth: 3,
        max_nodes: 12,
    };
    let tree = view.why_derived(links[2], TOTAL, budget).unwrap().unwrap();
    let impact = view.impact(links[0], TOTAL, budget).unwrap();
    assert_eq!(impact.derived, [(links[1], TOTAL), (links[2], TOTAL)]);
    for pair in links.windows(2) {
        assert!(tree.edges.contains(&((pair[1], TOTAL), (pair[0], TOTAL))));
    }
    assert!(!tree.truncated && !impact.truncated);
}

#[test]
fn a_two_hundred_link_chain_under_one_declaration_settles_in_one_phase() {
    let home = chain_home();
    let links = chain(&home, 200);
    assert_eq!(total(&home, links[199]), 200);

    let (_, receipt) = home
        .act(MAIN, |tx| tx.put(links[0], VALUE, int(11)))
        .expect("an edit at the head of the chain commits");
    let report = receipt.derived();
    assert_eq!(report.phases, 1, "{report:?}");
    assert_eq!(report.evaluated, 200, "{report:?}");
    assert_eq!(total(&home, links[199]), 210);
    assert_eq!(total(&home, links[100]), 111);
}

#[test]
fn a_cycle_through_derived_outputs_is_refused_and_leaves_the_branch_untouched() {
    let home = chain_home();
    let links = chain(&home, 3);
    let head = home.branch(MAIN).expect("main").head();

    // The first link now reads the last, which reads it through the chain.
    let refused = home.act(MAIN, |tx| {
        tx.put(links[0], PREVIOUS, vec![Value::Entity(links[2])])
    });
    match refused {
        Err(Error::DerivedCycle { output, entity }) => {
            assert_eq!(output, TOTAL);
            assert!(links.contains(&entity), "{entity:?}");
        }
        other => panic!("a cycle must be refused, not {other:?}"),
    }
    assert_eq!(home.branch(MAIN).expect("main").head(), head);
    assert_eq!(
        home.act(MAIN, |tx| tx.get(links[0], PREVIOUS))
            .expect("reads")
            .0,
        None
    );
    assert_eq!(total(&home, links[2]), 3);
    // The refusal names the same output whichever way the cycle is closed.
    let again = home.act(MAIN, |tx| {
        tx.put(links[0], PREVIOUS, vec![Value::Entity(links[2])])
    });
    assert!(matches!(
        again,
        Err(Error::DerivedCycle { output: TOTAL, .. })
    ));
    let (_, receipt) = home
        .act(MAIN, |tx| tx.put(links[0], VALUE, int(7)))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 3);
    assert_eq!(total(&home, links[2]), 9);
}

const WIDE: TableId = TableId::new(31);
/// How many plain field aspects the wide table declares, past any one
/// graph-wide bit mask.
const FIELDS: u32 = 160;
/// The field the wide output reads, beyond the first 128.
const WATCHED: u32 = 155;
const SUMMARY: SchemaAspectId = SchemaAspectId::new(FIELDS + 1);

fn wide_home(runs: &Arc<std::sync::atomic::AtomicU64>) -> Home {
    let open_field = [FieldPolicy::Open];
    let mut builder = Schema::builder().table(WIDE);
    for at in 1..=FIELDS + 1 {
        builder = builder.aspect(AspectDecl::fields(
            SchemaAspectId::new(at),
            WIDE,
            &open_field,
        ));
    }
    let runs = Arc::clone(runs);
    let schema = builder
        .derived(DerivedDecl::tracked(SUMMARY, move |reads, entity| {
            runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let watched = reads.get(entity, SchemaAspectId::new(WATCHED))?;
            Ok(DerivedOutput::Inline(int(int_of(watched.as_deref()) * 2)))
        }))
        .build()
        .expect("a schema of 161 field aspects is valid");
    open(&RamDisk::new(), schema, &clock())
}

#[test]
fn a_schema_of_more_than_a_hundred_and_fifty_field_aspects_wakes_only_readers_of_the_field_written()
{
    let runs = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let home = wide_home(&runs);
    let (entity, _) = home
        .act(MAIN, |tx| {
            let entity = tx.create(WIDE, 0, SCOPE)?;
            for at in 1..=FIELDS {
                tx.put(entity, SchemaAspectId::new(at), int(i64::from(at)))?;
            }
            Ok(entity)
        })
        .expect("every field commits");
    assert_eq!(
        home.act(MAIN, |tx| tx.get(entity, SUMMARY))
            .expect("reads")
            .0,
        Some(int(2 * i64::from(WATCHED)))
    );

    for unread in [3, 129, 154, 156, FIELDS] {
        let (_, receipt) = home
            .act(MAIN, |tx| {
                tx.put(entity, SchemaAspectId::new(unread), int(0))
            })
            .expect("an unread field commits");
        assert_eq!(receipt.derived().evaluated, 0, "field {unread}");
    }
    let (_, receipt) = home
        .act(MAIN, |tx| {
            tx.put(entity, SchemaAspectId::new(WATCHED), int(7))
        })
        .expect("the read field commits");
    assert_eq!(receipt.derived().evaluated, 1);
    assert_eq!(
        home.act(MAIN, |tx| tx.get(entity, SUMMARY))
            .expect("reads")
            .0,
        Some(int(14))
    );
}

#[test]
fn one_subject_table_cannot_have_two_rank_fields() {
    let builder = Schema::builder()
        .table(CHAIN)
        .table(LINKED.owner)
        .policy(LINKED.inherited(RebacPolicy::new()));
    let mut builder = LINKED.declare(builder);
    for field in [VALUE, PREVIOUS] {
        let (aspect, index) = DerivedDecl::rank_index(CHAIN, field, FieldPolicy::Open);
        builder = builder
            .aspect(AspectDecl::field(field, CHAIN, FieldPolicy::Open))
            .aspect(aspect)
            .derived(index);
    }
    assert!(matches!(builder.build(), Err(Error::Schema(_))));
}

fn damaged_chain(catch: bool) -> (Home, EntityId, EntityId, worth_store::Error) {
    const MARK: i64 = 0x4355_5252_454e_4359;
    let disk = RamDisk::new();
    let builder = Schema::builder()
        .table(CHAIN)
        .table(LINKED.owner)
        .policy(LINKED.inherited(RebacPolicy::new()));
    let schema = LINKED
        .declare(builder)
        .aspect(AspectDecl::field(VALUE, CHAIN, FieldPolicy::Open))
        .aspect(AspectDecl::field(PREVIOUS, CHAIN, FieldPolicy::Open))
        .aspect(AspectDecl::field(TOTAL, CHAIN, FieldPolicy::Open))
        .derived(DerivedDecl::tracked(TOTAL, move |r, id| {
            let value = int_of(r.get(id, VALUE)?.as_deref());
            let prior = match r.follow(id, PREVIOUS, 0)? {
                Some(parent) => match r.produced(parent, TOTAL) {
                    Ok(Some(DerivedOutput::Inline(fields))) => int_of(Some(fields)),
                    Ok(_) => 0,
                    Err(_) if catch => 0,
                    Err(error) => return Err(error),
                },
                None => 0,
            };
            Ok(DerivedOutput::Inline(int(prior + value.min(10))))
        }))
        .build()
        .unwrap();
    let home = open(&disk, schema.clone(), &clock());
    let ((healthy, reader, source), _) = home
        .act(MAIN, |tx| {
            // The source belongs to a different leaf from both readers.
            let mut rows = (0..160)
                .map(|_| LINKED.create(tx, 0, SCOPE))
                .collect::<Result<Vec<_>, _>>()?;
            rows.sort();
            let (healthy, reader, middle, source) = (rows[0], rows[1], rows[2], rows[100]);
            for row in rows {
                tx.put(row, VALUE, int(0))?;
            }
            tx.put(source, VALUE, int(MARK))?;
            tx.put(middle, PREVIOUS, vec![Value::Entity(source)])?;
            tx.put(reader, PREVIOUS, vec![Value::Entity(middle)])?;
            Ok((healthy, reader, source))
        })
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    // Damage only the input leaf, leaving the checkpoint's settled
    // outputs, directory and the two readers' own inputs intact.
    let file = "pages/slots.dat";
    let pages = disk.contents(file).unwrap();
    let (home, fault) = pages
        .windows(8)
        .enumerate()
        .filter(|(_, w)| *w == MARK.to_le_bytes())
        .find_map(|(at, _)| {
            assert!(disk.corrupt(file, at, &[pages[at] ^ 1]));
            if let Ok((candidate, _)) = Home::open(
                worth_store::RamMedia::new(&disk),
                schema.clone(),
                super::fixture::config(&clock()),
            ) && let Err(Error::Store(fault)) = candidate.act(MAIN, |tx| {
                tx.get(reader, VALUE)?;
                tx.get(source, VALUE)
            }) {
                return Some((candidate, fault));
            }
            assert!(disk.corrupt(file, at, &[pages[at]]));
            None
        })
        .expect("damaged the source leaf");
    let (_, receipt) = home.act(MAIN, |tx| tx.put(healthy, VALUE, int(7))).unwrap();
    assert_eq!(receipt.derived().evaluated, 1);
    assert_eq!(total(&home, healthy), 7);
    (home, healthy, reader, fault)
}

#[test]
fn a_faulted_input_defers_its_transitive_readers_but_not_independent_edits() {
    let (home, _, reader, _) = damaged_chain(false);
    let edit = home.act(MAIN, |tx| tx.put(reader, VALUE, int(2)));
    assert!(matches!(edit, Err(Error::Store(_))), "{edit:?}");
    assert_eq!(total(&home, reader), 10);
}

fn link_to_deferred_reader(catch: bool) {
    let (home, healthy, reader, fault) = damaged_chain(catch);
    let edit = home.act(MAIN, |tx| {
        tx.put(healthy, PREVIOUS, vec![Value::Entity(reader)])
    });
    assert!(
        matches!(&edit, Err(Error::Store(error)) if *error == fault),
        "{edit:?}"
    );
    assert!(home
        .act(MAIN, |tx| tx.get(healthy, PREVIOUS))
        .unwrap()
        .0
        .is_none());
    assert_eq!(total(&home, healthy), 7);
}

#[test]
fn a_new_link_to_a_deferred_reader_reports_the_original_page_fault() {
    link_to_deferred_reader(false);
}

#[test]
fn catching_a_deferred_output_read_cannot_commit_a_fallback() {
    link_to_deferred_reader(true);
}
