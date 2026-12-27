//! One pinned view opens its commit's derived graph once, whatever number
//! of causal reads it answers, and answers each as a view opened for that
//! read alone does. The graph belongs to that one view: no other reader,
//! commit or basis answers from it. Page loads count the graphs opened over
//! a settled head, and producer runs those rebuilt over a past commit.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::{CommitId, EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, CausalBudget, DerivedCauseTree, DerivedDecl, DerivedOutput, ImpactReport, ReadView,
    Schema, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

use super::classes::Class;
use super::fixture::{admit, clock, open, principal, SCOPE};

const LINK: TableId = TableId::new(30);
const VALUE: SchemaAspectId = SchemaAspectId::new(1);
/// The link before this one, if any.
const PREVIOUS: SchemaAspectId = SchemaAspectId::new(2);
/// Derived: this link's value plus the previous link's total.
const TOTAL: SchemaAspectId = SchemaAspectId::new(3);
/// Derived from the total, and sensitive.
const COST: SchemaAspectId = SchemaAspectId::new(4);
const LINKED: Class = Class {
    child: LINK,
    owner: TableId::new(36),
    via: 36,
};
/// Ten chains of six links each.
const CHAINS: usize = 10;
const LINKS: usize = 60;
const BUDGET: CausalBudget = CausalBudget {
    max_depth: 8,
    max_nodes: 100,
};

fn int(fields: Option<&[Value]>) -> i64 {
    match fields.and_then(|fields| fields.first()) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

fn schema(runs: &Arc<AtomicU64>) -> Schema {
    let runs = runs.clone();
    let schema = Schema::builder()
        .table(LINK)
        .table(LINKED.owner)
        .policy(LINKED.inherited(RebacPolicy::new()));
    LINKED
        .declare(schema)
        .aspect(AspectDecl::field(VALUE, LINK, FieldPolicy::Open))
        .aspect(AspectDecl::field(PREVIOUS, LINK, FieldPolicy::Open))
        .aspect(AspectDecl::field(TOTAL, LINK, FieldPolicy::Open))
        .aspect(AspectDecl::field(COST, LINK, FieldPolicy::Sensitive))
        .derived(DerivedDecl::tracked(TOTAL, move |reads, link| {
            runs.fetch_add(1, Ordering::Relaxed);
            let value = int(reads.get(link, VALUE)?.as_deref());
            let before = match reads.follow(link, PREVIOUS, 0)? {
                Some(previous) => int(reads.get(previous, TOTAL)?.as_deref()),
                None => 0,
            };
            Ok(DerivedOutput::Inline(vec![Value::Int(value + before)]))
        }))
        .derived(DerivedDecl::tracked(COST, |reads, link| {
            let total = int(reads.get(link, TOTAL)?.as_deref());
            Ok(DerivedOutput::Inline(vec![Value::Int(total * 2)]))
        }))
        .build()
        .unwrap()
}

/// A home reopened cold over its checkpoint, the links of its chains, and
/// how often the totals were computed.
struct World {
    home: Home,
    links: Vec<EntityId>,
    runs: Arc<AtomicU64>,
    reader: EntityId,
    auditor: EntityId,
}

impl World {
    fn new() -> Self {
        let (disk, runs) = (RamDisk::new(), Arc::default());
        let home = open(&disk, schema(&runs), &clock());
        let (reader, auditor) = (principal(1), principal(2));
        admit(&home, reader, SCOPE, &[Ability::Read]);
        let sensitive = [Ability::Read, Ability::ReadSensitive];
        admit(&home, auditor, SCOPE, &sensitive);
        let links = home.act(MAIN, |tx| {
            let mut links = Vec::with_capacity(LINKS);
            for at in 0..LINKS {
                let link = LINKED.create(tx, 0, SCOPE)?;
                tx.put(link, VALUE, vec![Value::Int(1)])?;
                if at >= CHAINS {
                    let previous = vec![Value::Entity(links[at - CHAINS])];
                    tx.put(link, PREVIOUS, previous)?;
                }
                links.push(link);
            }
            Ok(links)
        });
        let links = links.unwrap().0;
        home.checkpoint().unwrap();
        drop(home);
        Self {
            home: open(&disk, schema(&runs), &clock()),
            links,
            runs,
            reader,
            auditor,
        }
    }

    fn view(&self, who: EntityId, at: Option<CommitId>) -> ReadView {
        self.home.view(MAIN, who, at).unwrap()
    }

    /// What `read` answers and the tree nodes it loaded.
    fn loads<T>(&self, read: impl FnOnce() -> T) -> (T, u64) {
        let before = self.home.tree_loads().unwrap();
        let answer = read();
        (answer, self.home.tree_loads().unwrap() - before)
    }

    fn runs<T>(&self, read: impl FnOnce() -> T) -> (T, u64) {
        let before = self.runs.load(Ordering::Relaxed);
        let answer = read();
        (answer, self.runs.load(Ordering::Relaxed) - before)
    }

    /// The impact of every link's value, each read by `ask`.
    fn impacts(&self, ask: impl Fn(EntityId) -> ImpactReport) -> Vec<ImpactReport> {
        self.links.iter().map(|&link| ask(link)).collect()
    }
}

fn impact(view: &ReadView, link: EntityId) -> ImpactReport {
    view.impact(link, VALUE, BUDGET).unwrap()
}

fn cause(view: &ReadView, link: EntityId) -> DerivedCauseTree {
    view.why_derived(link, TOTAL, BUDGET).unwrap().unwrap()
}

#[test]
fn sixty_impacts_of_one_view_load_the_graph_of_one_and_answer_as_sixty_views_do() {
    let world = World::new();
    let fresh = world.impacts(|link| impact(&world.view(world.reader, None), link));
    assert_eq!(fresh[0].derived.len(), LINKS / CHAINS);

    // What opening the graph loads, beyond what its answer does.
    let one = world.view(world.reader, None);
    let first = world.loads(|| impact(&one, world.links[0])).1;
    let again = world.loads(|| impact(&one, world.links[0])).1;
    assert!(
        first > again,
        "a repeated impact opened the graph again: {first} then {again} loads"
    );

    let pin = world.view(world.reader, None);
    let (shared, cold) = world.loads(|| world.impacts(|link| impact(&pin, link)));
    let (repeated, warm) = world.loads(|| world.impacts(|link| impact(&pin, link)));
    assert_eq!((&shared, &repeated), (&fresh, &fresh));
    assert_eq!(cold - warm, first - again, "one graph for {LINKS} targets");

    // The other causal read answers from the same graph.
    let (causes, loads) = world.loads(|| world.links.iter().map(|&l| cause(&pin, l)).collect());
    let (same, repeat) = world.loads(|| world.links.iter().map(|&l| cause(&pin, l)).collect());
    let alone = |&link| cause(&world.view(world.reader, None), link);
    let alone: Vec<_> = world.links.iter().map(alone).collect();
    assert_eq!((&causes, &same), (&alone, &alone));
    assert_eq!(loads, repeat, "an explanation opened the graph again");
}

#[test]
fn a_past_commit_is_rebuilt_once_for_all_its_readers_and_a_new_head_never_answers_from_it() {
    let world = World::new();
    let (first, second) = (world.links[0], world.links[1]);
    let before = world.view(world.reader, None);
    let past = before.commit();
    let old = world.impacts(|link| impact(&before, link));
    // The first link joins the second one's chain.
    let edit = |tx: &mut worth_relational::Tx| tx.put(first, PREVIOUS, vec![Value::Entity(second)]);
    world.home.act(MAIN, edit).unwrap();

    let alone = world.view(world.reader, Some(past));
    let (_, rebuilt) = world.runs(|| impact(&alone, first));
    assert!(rebuilt >= LINKS as u64, "{rebuilt}");
    let pin = world.view(world.reader, Some(past));
    let ((), runs) = world.runs(|| {
        std::thread::scope(|threads| {
            for _ in 0..4 {
                threads.spawn(|| assert_eq!(world.impacts(|link| impact(&pin, link)), old));
            }
        });
    });
    assert_eq!(runs, rebuilt, "one rebuild serves every reader of the view");

    let head = world.view(world.reader, None);
    let moved = impact(&head, second).derived;
    assert_eq!(moved.len(), 2 * LINKS / CHAINS);
    assert!(moved.contains(&(first, TOTAL)));
    // A view of another commit derived from an open one opens its own.
    let revised = head.revision(past).unwrap();
    assert_eq!(world.impacts(|link| impact(&revised, link)), old);
    assert_eq!(impact(&head, second).derived, moved);
    assert_eq!(world.impacts(|link| impact(&before, link)), old);
}

#[test]
fn a_basis_kept_for_later_diffs_retains_no_graph() {
    let world = World::new();
    let past = world.view(world.reader, None).commit();
    let edit = |tx: &mut worth_relational::Tx| tx.put(world.links[0], VALUE, vec![Value::Int(2)]);
    world.home.act(MAIN, edit).unwrap();
    let pin = world.view(world.reader, Some(past));
    let (report, rebuilt) = world.runs(|| impact(&pin, world.links[0]));
    let basis = pin.basis();
    let (same, runs) = world.runs(|| impact(&basis, world.links[0]));
    assert_eq!((same, runs), (report, rebuilt));
}

#[test]
fn readers_of_unequal_clearance_neither_share_a_graph_nor_learn_that_another_opened_one() {
    let ask = |audited: bool| {
        let world = World::new();
        // Resolve both readers' rights before any page is counted.
        let (reader, auditor) = (world.reader, world.auditor);
        let full = world.view(auditor, None);
        let open = world.view(reader, None);
        if audited {
            for (at, report) in world.impacts(|link| impact(&full, link)).iter().enumerate() {
                let link = world.links[at];
                assert!(report.derived.contains(&(link, TOTAL)));
                assert!(report.derived.contains(&(link, COST)), "{report:?}");
            }
            assert!(full
                .why_derived(world.links[0], COST, BUDGET)
                .unwrap()
                .is_some());
        }
        open.exists(world.links[0]).unwrap();
        let (reports, loads) = world.loads(|| world.impacts(|link| impact(&open, link)));
        assert!(open
            .why_derived(world.links[0], COST, BUDGET)
            .unwrap()
            .is_none());
        // The auditor's graph is still its own after the reader's.
        let costs = |report: &ImpactReport| report.derived.iter().any(|cell| cell.1 == COST);
        assert!(costs(&impact(&full, world.links[0])));
        assert!(!reports.iter().any(costs), "{reports:?}");
        (reports, loads)
    };
    assert_eq!(ask(true), ask(false));
}
