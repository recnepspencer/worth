//! An answer that probed a range of rows stands only while no row has moved
//! in or out of it: a row another producer has settled since, or one that
//! took a new rank from the member it belongs to.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_relational::settle_unsealed;

const PIECE: TableId = TableId::new(61);
const PIECE_TEAM: SchemaAspectId = SchemaAspectId::new(61);
const PIECE_OF: SchemaAspectId = SchemaAspectId::new(62);
const PLACED: SchemaAspectId = SchemaAspectId::new(63);
const PIECE_VIA: u32 = 61;
const NONE: i64 = -1;

/// Each member has one piece, placed at the member's score and ranked where
/// the member is, though nothing in the piece's rows says so. `WINNER` is
/// the least place among the pieces of the members ranked before it.
fn nearest(runs: &Arc<AtomicUsize>) -> Schema {
    let runs = runs.clone();
    let place = DerivedDecl::tracked(PLACED, |reads, piece| {
        let member = reads.follow(piece, PIECE_OF, 0)?.unwrap();
        let score = reads.get(member, SCORE)?.unwrap();
        Ok(DerivedOutput::Inline(score.to_vec()))
    });
    let elect = DerivedDecl::tracked(WINNER, move |reads, id| {
        runs.fetch_add(1, Ordering::Relaxed);
        let team = reads.follow(id, OWNER, 0)?.unwrap();
        Ok(DerivedOutput::Inline(
            match reads.probe_earlier(team, PLACED, neighbor(false))?.first() {
                Some(piece) => reads.get(*piece, PLACED)?.unwrap().to_vec(),
                None => vec![Value::Int(NONE)],
            },
        ))
    });
    let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let open = |aspect, table| AspectDecl::field(aspect, table, FieldPolicy::Open);
    let vias = [VIA, PIECE_VIA].map(RelationKind::new).into_iter();
    let one = GraphLaw::Cardinality {
        max_out: Some(1),
        max_in: None,
    };
    members()
        .policy(vias.fold(RebacPolicy::new(), RebacPolicy::inherit_through))
        .table(PIECE)
        .relation(RelationDecl::new(PIECE_VIA, PIECE, TEAM).laws(&[one, GraphLaw::SamePartition]))
        .disclosed_with(PIECE, TEAM, PIECE_VIA)
        .aspect(field)
        // v2-guard: global-footprint ordered reference for reuse across all prior probes
        .derived(posting.footprint(RANK, |_| Ok(worth_value::Footprint::All.into())))
        .aspect(open(RANK, MEMBER))
        .aspect(open(WINNER, MEMBER))
        .aspect(open(PIECE_TEAM, PIECE))
        .aspect(open(PIECE_OF, PIECE))
        .aspect(open(PLACED, PIECE))
        .index(IndexDecl::Ordered {
            aspect: PLACED,
            field: 0,
        })
        .partition_index(PLACED, PIECE_TEAM)
        .derived(place.ranked(RANK, PIECE_OF))
        .derived(
            elect
                .ranked(RANK, OWNER)
                .observes(
                    worth_relational::Observed::Aspect(PLACED),
                    worth_relational::Reach::Settled,
                )
                .reads_indexes(),
        )
        .build()
        .unwrap()
}

/// A member's rank and score.
type Placed = (u64, i64);

/// The least score ranked before each member.
fn expected(placed: &[Placed]) -> Vec<Value> {
    let least = |rank| {
        let before = placed.iter().filter(|(other, _)| *other < rank);
        before.map(|(_, score)| *score).min().unwrap_or(NONE)
    };
    placed.iter().map(|p| Value::Int(least(p.0))).collect()
}

struct World {
    db: Race,
    base: Arc<DbRoot>,
    members: Vec<EntityId>,
    runs: Arc<AtomicUsize>,
    workers: ExecutionRequestPolicy,
}

impl World {
    fn new(placed: &[Placed], workers: ExecutionRequestPolicy) -> Self {
        let runs = Arc::default();
        let db = Race::new(nearest(&runs));
        let mut seed = db.begin(&db.genesis, 1);
        let team = seed
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let mut members = Vec::new();
        for _ in placed {
            let id = seed.create_child(MEMBER, team).unwrap();
            seed.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
            let piece = seed.create_child(PIECE, team).unwrap();
            for (field, of) in [(PIECE_TEAM, team), (PIECE_OF, id)] {
                seed.put(piece, field, vec![Value::Entity(of)]).unwrap();
            }
            members.push(id);
        }
        place(&mut seed, &members, placed);
        let base = db.publish(&db.genesis, &db.seal(seed), 1);
        Self {
            db,
            base,
            members,
            runs,
            workers,
        }
    }

    /// A draft that places the members, offered what `earlier` settled.
    fn settled(&self, placed: &[Placed], earlier: Option<&Tx>) -> (Tx, usize) {
        let mut tx = self.db.begin(&self.base, 2);
        place(&mut tx, &self.members, placed);
        if let Some(earlier) = earlier {
            assert!(tx.offer(earlier.rehearsal().unwrap().clone()));
        }
        self.runs.store(0, Ordering::Relaxed);
        settle_unsealed(&mut tx, &unbounded(self.workers)).unwrap();
        (tx, self.runs.load(Ordering::Relaxed))
    }

    /// What the members' winners are once a draft of `placed`, offered what
    /// `earlier` settled, has landed.
    fn landed(&self, placed: &[Placed], earlier: &Tx) -> Vec<Value> {
        let mut tx = self.db.begin(&self.base, 2);
        place(&mut tx, &self.members, placed);
        assert!(tx.offer(earlier.rehearsal().unwrap().clone()));
        let head = self.db.publish(&self.base, &self.db.seal(tx), 2);
        let mut tx = self.db.begin(&head, 9);
        let mut winner = |&id| tx.get(id, WINNER).unwrap().unwrap().to_vec().remove(0);
        self.members.iter().map(&mut winner).collect()
    }
}

fn place(tx: &mut Tx, members: &[EntityId], placed: &[Placed]) {
    for (&id, &(rank, score)) in members.iter().zip(placed) {
        tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
        tx.put(id, SCORE, vec![Value::Int(score)]).unwrap();
    }
}

#[test]
fn a_probe_is_reused_exactly_while_no_row_crosses_what_it_searched() {
    let workers = ExecutionRequestPolicy::Serial;
    let w = World::new(&[(10, 5), (20, 3), (30, 7)], workers);
    // Nobody is ranked after the last member; its piece moves and nothing runs.
    let (first, _) = w.settled(&[(10, 6), (20, 3), (30, 7)], None);
    let (same, ran) = w.settled(&[(10, 6), (20, 3), (30, 8)], Some(&first));
    assert_eq!(ran, 0);
    // The first piece moves beyond the one the last member found.
    let (mut moved, ran) = w.settled(&[(10, 4), (20, 3), (30, 8)], Some(&same));
    assert_eq!(ran, 1);
    // The middle member is ranked last and then back. Its piece has not been
    // written since the head: only its rank takes it out of the last one's
    // search, and in again below what that found.
    for placed in [[(10, 4), (40, 3), (30, 8)], [(10, 4), (20, 3), (30, 8)]] {
        let (next, ran) = w.settled(&placed, Some(&moved));
        assert!(ran >= 1);
        assert_eq!(w.landed(&placed, &next), expected(&placed));
        moved = next;
    }
}

#[test]
fn any_order_of_reused_drafts_settles_what_each_one_places() {
    let automatic = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    for (seed, workers) in [
        (1, ExecutionRequestPolicy::Serial),
        (2, ExecutionRequestPolicy::Serial),
        (3, automatic),
    ] {
        let mut state = seed;
        let mut next = move |below: u64| {
            state = u64::wrapping_mul(state, 6_364_136_223_846_793_005).wrapping_add(1);
            (state >> 33) % below
        };
        let mut placed: Vec<Placed> = (0..6).map(|at| (7 * at + 6, 20)).collect();
        let w = World::new(&placed, workers);
        // The first member's score always differs from the head's. The
        // others may keep theirs, or come back to it.
        placed[0].1 = 21;
        let (mut earlier, _) = w.settled(&placed, None);
        let (mut reused, mut fresh) = (0, 0);
        for draft in 0..20 {
            let at = next(6) as usize;
            if next(3) == 0 {
                // No two members of a team share a rank.
                placed[at].0 = 6 * (1 + next(12)) + at as u64;
            } else {
                placed[at].1 = 4 * i64::try_from(next(6)).unwrap() + i64::from(at == 0);
            }
            let (settled, ran) = w.settled(&placed, Some(&earlier));
            reused += ran;
            fresh += w.settled(&placed, None).1;
            earlier = settled;
            let landed = w.landed(&placed, &earlier);
            assert_eq!(landed, expected(&placed), "seed {seed}, draft {draft}");
        }
        assert!(reused < fresh, "{reused} runs, against {fresh}");
    }
}
