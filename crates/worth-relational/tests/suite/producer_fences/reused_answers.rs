//! A draft takes up what an earlier one settled only in the open home, and
//! under the program, that settled it. Every identifier of a home can be
//! repeated by another, so none of them says so.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_id::CommitId;
use worth_relational::{settle_unsealed, Advance, Advancing, BranchRef};

type Runs = Arc<AtomicUsize>;

/// `WINNER` is `factor` times the member's own score.
fn scaled(factor: i64, runs: &Runs) -> Schema {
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

struct World {
    db: Race,
    base: Arc<DbRoot>,
    team: EntityId,
    member: EntityId,
}

impl World {
    fn new(schema: Schema) -> Self {
        let db = Race::new(schema);
        let mut seed = db.begin(&db.genesis, 1);
        let team = seed
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let member = joined(&mut seed, team);
        let base = db.publish(&db.genesis, &db.seal(seed), 1);
        Self {
            db,
            base,
            team,
            member,
        }
    }

    fn reference(&self) -> BranchRef {
        *self.base.reference(MAIN).unwrap()
    }

    /// A draft that sets the member's score to 5.
    fn edit(&self, nonce: u64) -> Tx {
        let mut tx = self.db.begin(&self.base, nonce);
        tx.put(self.member, SCORE, vec![Value::Int(5)]).unwrap();
        tx
    }

    fn settled(&self, nonce: u64) -> Tx {
        let mut tx = self.edit(nonce);
        settle_unsealed(&mut tx, ExecutionRequestPolicy::Serial).unwrap();
        tx
    }

    /// The next member `tx` would give birth to.
    fn born(&self, mut tx: Tx) -> EntityId {
        tx.create_child(MEMBER, self.team).unwrap()
    }

    fn landed(&self, tx: Tx) -> Value {
        let head = self.db.publish(&self.base, &self.db.seal(tx), 2);
        let mut tx = self.db.begin(&head, 9);
        let cell = tx.get(self.member, WINNER).unwrap().unwrap();
        cell.to_vec().remove(0)
    }
}

fn joined(tx: &mut Tx, team: EntityId) -> EntityId {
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

#[test]
fn an_answer_settled_for_another_operation_is_refused() {
    let here = World::new(scaled(1, &Runs::default()));
    let settled = here.settled(2);
    let mut merge = here.edit(3);
    merge.set_advance(Advancing {
        advance: Advance::Merge,
        merge_source: Some(CommitId::from_bytes([3; 32])),
        adopts: None,
    });
    assert!(!merge.offer(settled.rehearsal().unwrap().clone()));
    assert_eq!(here.born(merge), here.born(here.edit(3)));
}
