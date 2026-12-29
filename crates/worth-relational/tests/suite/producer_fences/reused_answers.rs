//! A draft takes up what an earlier one settled only in the open home, and
//! under the program, that settled it. Every identifier of a home can be
//! repeated by another, so none of them says so.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_id::CommitId;
use worth_relational::{settle_unsealed, Advance, Advancing, BranchRef};

pub(super) type Runs = Arc<AtomicUsize>;

/// `WINNER` is `factor` times the member's own score.
pub(super) fn scaled(factor: i64, runs: &Runs) -> Schema {
    let runs = runs.clone();
    let scale = DerivedDecl::tracked(WINNER, move |reads, id| {
        runs.fetch_add(1, Ordering::Relaxed);
        let [Value::Int(score)] = *reads.get(id, SCORE)?.unwrap() else {
            panic!("a score is an integer")
        };
        Ok(DerivedOutput::Inline(vec![Value::Int(factor * score)]))
    });
    members()
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .derived(scale)
        .build()
        .unwrap()
}

pub(super) struct World {
    pub(super) db: Race,
    pub(super) base: Arc<DbRoot>,
    pub(super) team: EntityId,
    pub(super) member: EntityId,
}

impl World {
    pub(super) fn new(schema: Schema) -> Self {
        let db = Race::new(schema);
        let scope = ScopeKey::__from_raw_storage(1);
        let mut rows = None;
        let base = db.seeded(scope, |seed| {
            let team = seed.create_owner(TEAM, scope).unwrap();
            rows = Some((team, joined(seed, team)));
        });
        let (team, member) = rows.unwrap();
        Self {
            db,
            base,
            team,
            member,
        }
    }

    pub(super) fn reference(&self) -> BranchRef {
        *self.base.reference(MAIN).unwrap()
    }

    /// A draft that sets the member's score to 5.
    pub(super) fn edit(&self, nonce: u64) -> Tx {
        let mut tx = self.db.begin(&self.base, nonce);
        tx.put(self.member, SCORE, vec![Value::Int(5)]).unwrap();
        tx
    }

    pub(super) fn settled(&self, nonce: u64) -> Tx {
        let mut tx = self.edit(nonce);
        settle_unsealed(&mut tx, &unbounded(ExecutionRequestPolicy::Serial)).unwrap();
        tx
    }

    /// The next member `tx` would give birth to.
    pub(super) fn born(&self, mut tx: Tx) -> EntityId {
        tx.create_child(MEMBER, self.team).unwrap()
    }

    fn landed(&self, tx: Tx) -> Value {
        let head = self.db.publish(&self.base, &self.db.seal(tx), 2);
        let mut tx = self.db.begin(&head, 9);
        let cell = tx.get(self.member, WINNER).unwrap().unwrap();
        cell.to_vec().remove(0)
    }
}

pub(super) fn joined(tx: &mut Tx, team: EntityId) -> EntityId {
    let id = tx.create_child(MEMBER, team).unwrap();
    tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
    tx.put(id, SCORE, vec![Value::Int(0)]).unwrap();
    id
}

#[test]
fn an_answer_settled_in_another_open_home_or_program_is_refused() {
    let (single, double) = (Runs::default(), Runs::default());
    let schema = scaled(1, &single);
    let here = World::new(schema.clone());
    let settled = here.settled(2);
    let answer = settled.rehearsal().unwrap();

    // Here it saves the run, and names what the draft then gives birth to.
    single.store(0, Ordering::Relaxed);
    let mut tx = here.edit(3);
    assert!(tx.offer(answer.clone()));
    assert_eq!(here.born(tx), here.born(here.edit(2)));
    let mut tx = here.edit(3);
    assert!(tx.offer(answer.clone()));
    assert_eq!(here.landed(tx), Value::Int(5));
    assert_eq!(single.load(Ordering::Relaxed), 0);

    // The same program opened elsewhere, another program elsewhere, and
    // another program over the pins of this very home.
    let mut reopened = World::new(scaled(2, &double));
    reopened.db.pins = here.db.pins.clone();
    for (there, expected) in [
        (World::new(schema), 5),
        (World::new(scaled(2, &double)), 10),
        (reopened, 10),
    ] {
        assert_eq!(there.reference(), here.reference());
        assert_eq!(there.member, here.member);
        let mut tx = there.edit(3);
        assert!(!tx.offer(answer.clone()));
        assert_ne!(there.born(tx), there.born(there.edit(2)));
        let mut tx = there.edit(3);
        assert!(!tx.offer(answer.clone()));
        assert_eq!(there.landed(tx), Value::Int(expected));
    }
}

/// Merging `source`, or adopting a gesture that stands at it.
pub(super) fn merging(source: CommitId) -> Advancing {
    Advancing {
        advance: Advance::Merge,
        merge_source: Some(source),
        adopts: None,
    }
}

fn adopting(source: CommitId) -> Advancing {
    Advancing {
        advance: Advance::GestureAdopt,
        merge_source: None,
        adopts: Some((MAIN, source)),
    }
}

#[test]
fn an_answer_settled_for_another_operation_is_refused() {
    let here = World::new(scaled(1, &Runs::default()));
    let settled = here.settled(2);
    let mut merge = here.edit(3);
    merge.set_advance(merging(here.reference().head)).unwrap();
    assert!(!merge.offer(settled.rehearsal().unwrap().clone()));
    assert_eq!(here.born(merge), here.born(here.edit(3)));
}

#[test]
fn a_draft_that_turns_to_another_operation_gives_up_what_it_was_offered() {
    let runs = Runs::default();
    let here = World::new(scaled(1, &runs));
    let source = here.reference().head;
    let earlier = here.db.genesis.reference(MAIN).unwrap().head;
    let mut first = here.edit(2);
    first.set_advance(merging(source)).unwrap();
    settle_unsealed(&mut first, &unbounded(ExecutionRequestPolicy::Serial)).unwrap();
    let offered = || {
        let mut tx = here.edit(3);
        tx.set_advance(merging(source)).unwrap();
        assert!(tx.offer(first.rehearsal().unwrap().clone()));
        runs.store(0, Ordering::Relaxed);
        tx
    };
    let settle = |tx: &mut Tx| {
        settle_unsealed(tx, &unbounded(ExecutionRequestPolicy::Serial)).unwrap();
        runs.load(Ordering::Relaxed)
    };

    // Told again what it already is, a draft keeps both.
    let mut same = offered();
    same.set_advance(merging(source)).unwrap();
    assert_eq!(settle(&mut same), 0);
    assert_eq!(here.born(same), here.born(here.edit(2)));

    for other in [merging(earlier), adopting(source), adopting(earlier)] {
        let mut tx = offered();
        tx.set_advance(other).unwrap();
        assert_eq!(settle(&mut tx), 1, "{other:?}");
        assert_eq!(here.born(tx), here.born(here.edit(3)), "{other:?}");
    }
}

#[test]
fn rows_named_for_one_operation_cannot_be_taken_to_another() {
    let here = World::new(scaled(1, &Runs::default()));
    let settled = here.settled(2);
    let mut tx = here.edit(3);
    assert!(tx.offer(settled.rehearsal().unwrap().clone()));
    tx.create_child(MEMBER, here.team).unwrap();
    let other = merging(here.reference().head);
    assert_eq!(tx.set_advance(other), Err(Error::MergePlanChanged));

    // Under its own nonce no other draft names a row the same.
    let mut own = here.edit(3);
    own.create_child(MEMBER, here.team).unwrap();
    own.set_advance(other).unwrap();
}
