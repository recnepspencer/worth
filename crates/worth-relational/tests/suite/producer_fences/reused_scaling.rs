//! What taking up an earlier settlement costs: each answer is gone through
//! a fixed number of times whatever the length of the chain it is in, and
//! the evidence carried along is that of the answers now standing, however
//! many drafts came before.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_relational::{settle_unsealed, Rehearsal};
use worth_value::InlineBytes;

pub(super) type Runs = Arc<AtomicUsize>;
pub(super) const LABEL: TableId = TableId::new(61);
pub(super) const LABEL_OWNER: SchemaAspectId = SchemaAspectId::new(61);
pub(super) const LABEL_AT: SchemaAspectId = SchemaAspectId::new(62);
pub(super) const LABEL_VIA: u32 = 61;

/// `WINNER` is the member's own score plus that of the member its `TAG`
/// names, so the members make one chain. A ranked chain settles rank by rank.
fn chained(ranked: bool, runs: &Runs) -> Schema {
    let runs = runs.clone();
    let mut sum = DerivedDecl::tracked(WINNER, move |reads, id| {
        runs.fetch_add(1, Ordering::Relaxed);
        let int = |cell: Option<Arc<[Value]>>| match cell.as_deref() {
            Some([Value::Int(value)]) => *value,
            _ => 0,
        };
        let own = int(reads.get(id, SCORE)?);
        let before = match reads.get(id, TAG)?.as_deref() {
            Some([Value::Entity(before)]) => int(reads.get(*before, WINNER)?),
            _ => 0,
        };
        Ok(DerivedOutput::Inline(vec![Value::Int(own + before)]))
    });
    let mut schema = members();
    if ranked {
        let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
        schema = schema
            .aspect(field)
            .derived(posting.footprint(RANK, |cell| {
                let [Value::UInt(rank)] = cell else { panic!() };
                Ok(worth_value::Footprint::Keys(vec![*rank]).into())
            }));
        sum = sum.ranked_auto(RANK, OWNER, &[], &[]);
    }
    schema
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .derived(sum)
        .build()
        .unwrap()
}

pub(super) struct World {
    pub(super) db: Race,
    pub(super) base: Arc<DbRoot>,
    pub(super) members: Vec<EntityId>,
    runs: Runs,
}

impl World {
    pub(super) fn new(schema: Schema, runs: Runs, members: u64) -> Self {
        let db = Race::new(schema);
        let mut seed = db.begin(&db.genesis, 1);
        let team = seed
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let mut made: Vec<EntityId> = Vec::new();
        for rank in 0..members {
            let id = seed.create_child(MEMBER, team).unwrap();
            seed.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
            seed.put(id, SCORE, vec![Value::Int(1)]).unwrap();
            seed.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
            if let Some(&before) = made.last() {
                seed.put(id, TAG, vec![Value::Entity(before)]).unwrap();
            }
            made.push(id);
        }
        let base = db.publish(&db.genesis, &db.seal(seed), 1);
        Self {
            db,
            base,
            members: made,
            runs,
        }
    }

    /// Settles a draft giving the members `scores`, offered `earlier`, and
    /// tells how many producers ran.
    fn preview(&self, scores: &[i64], earlier: Option<&Rehearsal>) -> (Rehearsal, usize) {
        let mut tx = self.db.begin(&self.base, 2);
        for (&member, &score) in self.members.iter().zip(scores) {
            tx.put(member, SCORE, vec![Value::Int(score)]).unwrap();
        }
        if let Some(earlier) = earlier {
            assert!(tx.offer(earlier.clone()));
        }
        self.runs.store(0, Ordering::Relaxed);
        settle_unsealed(&mut tx, &unbounded(ExecutionRequestPolicy::Serial)).unwrap();
        let settled = tx.rehearsal().unwrap().clone();
        (settled, self.runs.load(Ordering::Relaxed))
    }
}

/// What it costs to settle a chain of `links` again as it was just settled.
fn replayed(ranked: bool, links: u64) -> u64 {
    let runs = Runs::default();
    let w = World::new(chained(ranked, &runs), runs, links);
    let (first, ran) = w.preview(&[5], None);
    assert_eq!(ran as u64, links);
    let (again, ran) = w.preview(&[5], Some(&first));
    assert_eq!(ran, 0);
    again.examined()
}

#[test]
fn a_chain_is_taken_up_in_a_fixed_number_of_looks_at_each_link() {
    for ranked in [false, true] {
        for links in [32, 128, 512] {
            let examined = replayed(ranked, links);
            let looks = links..=2 * links;
            assert!(
                looks.contains(&examined),
                "{examined} looks at {links} links, ranked: {ranked}"
            );
        }
    }
}

/// Members, and the labels a producer on them may emit.
pub(super) fn labels() -> SchemaBuilder {
    let one = GraphLaw::Cardinality {
        max_out: Some(1),
        max_in: None,
    };
    let policy = [VIA, LABEL_VIA]
        .into_iter()
        .fold(RebacPolicy::new(), |policy, via| {
            policy.inherit_through(RelationKind::new(via))
        });
    members()
        .policy(policy)
        .table(LABEL)
        .relation(RelationDecl::new(LABEL_VIA, LABEL, TEAM).laws(&[one, GraphLaw::SamePartition]))
        .disclosed_with(LABEL, TEAM, LABEL_VIA)
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(LABEL_OWNER, LABEL, FieldPolicy::Open))
        .aspect(AspectDecl::field(LABEL_AT, LABEL, FieldPolicy::Open))
}

/// Each member emits one label at its score, and reads the label it had.
pub(super) fn labelled(runs: &Runs) -> Schema {
    let runs = runs.clone();
    let label = DerivedDecl::tracked(WINNER, move |reads, id| {
        runs.fetch_add(1, Ordering::Relaxed);
        let departing = reads.departing(LABEL, &[LABEL_AT])?;
        let at = reads.get(id, SCORE)?.unwrap().to_vec();
        let team = reads.follow(id, OWNER, 0)?.unwrap();
        let fields = vec![
            (LABEL_OWNER, vec![Value::Entity(team)]),
            (LABEL_AT, at.clone()),
        ];
        reads.emit(LABEL, InlineBytes::default(), fields)?;
        let before = departing.first().map(|row| row.fields[0][0].clone());
        Ok(DerivedOutput::Inline(vec![
            before.unwrap_or_else(|| at.into_iter().next().unwrap())
        ]))
    });
    labels()
        .derived(
            label
                .emits(LABEL)
                .disclosed_emission(LABEL, LABEL_OWNER)
                .terminal_rows(&[], &[]),
        )
        .build()
        .unwrap()
}

#[test]
fn repeated_previews_carry_the_evidence_of_the_standing_answers_and_no_more() {
    let runs = Runs::default();
    let w = World::new(labelled(&runs), runs, 4);
    // Three answers stand from one preview to the next, and one is replaced.
    let scores = |round: i64| [7, 7, 7, 10 + round % 2];
    let (mut last, ran) = w.preview(&scores(0), None);
    assert_eq!(ran, 4);
    let evidence = last.opening_reads();
    assert!(evidence >= 4, "every member read the label it had");
    for round in 1..=24 {
        let (settled, ran) = w.preview(&scores(round), Some(&last));
        assert_eq!(ran, 1, "round {round}");
        assert_eq!(settled.opening_reads(), evidence, "round {round}");
        last = settled;
    }
    let (settled, ran) = w.preview(&scores(24), Some(&last));
    assert_eq!((ran, settled.opening_reads()), (0, evidence));
}
