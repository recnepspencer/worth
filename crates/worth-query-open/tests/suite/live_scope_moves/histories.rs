//! Random histories over many tied keys: rows move between visible, hidden
//! and denied scopes and change, are born and die, across undo, redo,
//! merges, branch switches and moving authority. Every live view, polled
//! only when woken, and every page walk in progress must match a fresh
//! read ordered by [`Kind::listing`].
//!
//! `WORTH_MOVE_SEEDS` sets how many histories run and `WORTH_MOVE_BASE`
//! the first seed.

use std::sync::Arc;

use worth_query_decl::{EntityId, EntityRef, Rights, ScopeKey};
use worth_query_host::{BranchId, Cursor, Grant, GrantTarget, Session, MAIN};

use super::super::fixture::VIEWER;
use super::views::{changes, relayed, Source, View};
use super::{
    shown, visible, world, Item, Kind, MoveOp, Moves, World, CLEARED, CODES, DENIED, HIDDEN, LIMIT,
    SEEN,
};

const STEPS: u64 = 70;
const SCOPES: [ScopeKey; 6] = [SEEN[0], SEEN[1], SEEN[2], CLEARED, HIDDEN, DENIED];

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// A consumer part of the way through a listing.
struct Walk {
    kind: Kind,
    after: Option<(Cursor, (bool, i64, EntityId))>,
}

impl Walk {
    fn new(kind: Kind) -> Self {
        Self { kind, after: None }
    }

    /// Reads the next page and holds it to the rows past the last one seen.
    fn turn(&mut self, session: &Session<Moves>, context: &str) {
        let Self { kind, after } = self;
        let page = kind.after(session, after.as_ref().map(|(cursor, _)| cursor));
        let page = page.unwrap_or_else(|refused| panic!("{context}: {refused}"));
        let mut rest = kind.listing(&visible(session));
        if let Some((_, last)) = after {
            rest.retain(|row| kind.position(row) > *last);
        }
        let more = rest.len() > LIMIT;
        rest.truncate(LIMIT);
        let rows = shown(page.rows());
        assert_eq!(rows, rest, "{context}: a walk of {kind:?}");
        assert_eq!(page.next().is_some(), more, "{context}: {kind:?} goes on");
        *after = (page.next().cloned()).zip(rows.last().map(|row| kind.position(row)));
    }
}

/// The readers of one history: `roaming` switches branches and its views
/// follow it; `fixed` stays on `MAIN`, its views sharing one watch.
struct Readers {
    roaming: Session<Moves>,
    fixed: Session<Moves>,
    following: Vec<View>,
    shared: Vec<View>,
    walks: Vec<Walk>,
    fixed_walks: Vec<Walk>,
}

impl Readers {
    fn open(world: &World, code: i64) -> Self {
        let session = || world.home.session(world.reader.principal()).unwrap();
        let (roaming, fixed) = (session(), session());
        let mut following = Source::Session(&roaming).views(code);
        following.push(changes(&roaming));
        let streams = Arc::new(fixed.live_streams().unwrap());
        let mut shared = Source::Shared(&streams).views(code);
        shared.push(relayed(&streams).unwrap());
        Self {
            roaming,
            fixed,
            following,
            shared,
            walks: Self::walks(code),
            fixed_walks: Self::walks(code),
        }
    }

    fn walks(code: i64) -> Vec<Walk> {
        let kinds = [
            Kind::FirstOfCode(code),
            Kind::Lowest,
            Kind::Highest,
            Kind::ByRisk,
        ];
        kinds.map(Walk::new).into()
    }

    fn switch(&mut self, to: BranchId, code: i64) {
        self.roaming.branches().switch(to).unwrap();
        self.following.iter().for_each(View::wake);
        // A cursor belongs to the branch it was issued on.
        self.walks = Self::walks(code);
    }

    /// Settles every view, or some of them, and turns some walks.
    fn check(&mut self, rng: &mut Rng, every: bool, context: &str) {
        for (views, session) in [
            (&mut self.following, &self.roaming),
            (&mut self.shared, &self.fixed),
        ] {
            for view in views {
                if every || rng.below(3) == 0 {
                    view.settle(session, context);
                }
            }
        }
        for (walks, session) in [
            (&mut self.walks, &self.roaming),
            (&mut self.fixed_walks, &self.fixed),
        ] {
            for walk in walks {
                if rng.below(3) == 0 {
                    walk.turn(session, context);
                }
            }
        }
    }
}

/// How many moves a history made and how many merges and undos landed.
#[derive(Default)]
struct Reached {
    moves: u64,
    merges: u64,
    undos: u64,
    switches: u64,
}

fn edit(world: &World, rng: &mut Rng, rows: &[EntityRef<Item>], reached: &mut Reached) {
    let mut ops = Vec::new();
    let mut moves = 0_u64;
    for _ in 0..=rng.below(3) {
        let row = rng.pick(rows);
        let what = rng.below(6);
        let value = rng.below(3);
        let scope = rng.pick(&SCOPES);
        match what {
            0 => ops.push(MoveOp::SetRank {
                row,
                rank: value as i64,
            }),
            1 => ops.push(MoveOp::SetCode {
                row,
                code: value as i64 % CODES,
            }),
            2 => ops.push(MoveOp::SetRisk {
                row,
                risk: value as i64,
            }),
            _ => {
                moves += 1;
                ops.push(MoveOp::MoveScope { row, scope });
            }
        }
    }
    let landed = world.run(ops);
    // An edit of a row the branch no longer holds is refused whole.
    if landed.is_ok() {
        reached.moves += moves;
    }
}

/// Grants or withdraws one row for the reader, in whichever scope it is.
fn regrant(world: &World, rng: &mut Rng, row: EntityRef<Item>) {
    let at = GrantTarget::Entity(row.id());
    let id = worth_query_host::grant_named(format!("row {:?}", row.id()).as_bytes());
    if world.home.govern(|tx| tx.revoke(at, id)).is_ok() {
        return;
    }
    let (who, rights) = (world.reader.principal(), Rights::of(VIEWER));
    let grant = match rng.below(2) {
        0 => Grant::allow(id, who, rights, at),
        _ => Grant::deny(id, who, rights, at),
    };
    world.home.govern(|tx| tx.grant(&grant)).unwrap();
}

fn history(seed: u64, reached: &mut Reached) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let world = world();
    let code = rng.below(CODES as usize) as i64;
    let mut rows: Vec<EntityRef<Item>> = Vec::new();
    for _ in 0..12 {
        let (scope, code) = (rng.pick(&SCOPES), rng.below(2) as i64);
        rows.push(
            world
                .run(vec![MoveOp::Insert {
                    scope,
                    code,
                    rank: 1,
                    risk: 0,
                }])
                .unwrap()[0],
        );
    }
    let mut readers = Readers::open(&world, code);
    let mut side = None;
    for step in 0..STEPS {
        let op = rng.below(24);
        let context = format!("seed {seed} step {step} op {op}");
        match op {
            0..=12 => edit(&world, &mut rng, &rows, reached),
            13 => {
                let (scope, rank) = (rng.pick(&SCOPES), rng.below(2) as i64);
                rows.push(
                    world
                        .run(vec![MoveOp::Insert {
                            scope,
                            code,
                            rank,
                            risk: 0,
                        }])
                        .unwrap()[0],
                );
            }
            14 => {
                let row = rng.pick(&rows);
                drop(world.run(vec![MoveOp::Delete { row }]));
            }
            15 | 16 => {
                reached.undos += u64::from(
                    world
                        .editor
                        .history()
                        .undo(&world.editor.branch_head().unwrap())
                        .is_ok(),
                )
            }
            17 => drop(
                world
                    .editor
                    .history()
                    .redo(&world.editor.branch_head().unwrap()),
            ),
            18 => {
                let row = rng.pick(&rows);
                regrant(&world, &mut rng, row);
            }
            19 | 20 => {
                let side =
                    *side.get_or_insert_with(|| world.editor.branches().create("side").unwrap());
                let to = rng.pick(&[MAIN, side]);
                readers.switch(to, code);
                reached.switches += 1;
            }
            21 | 22 => {
                if let Some(side) = side {
                    let to = rng.pick(&[MAIN, side]);
                    world.editor.branches().switch(to).unwrap();
                }
            }
            _ => {
                if let Some(side) = side {
                    let here = world.editor.current_branch().unwrap();
                    world.editor.branches().switch(MAIN).unwrap();
                    let merged = (world.editor.branches()).merge_branch(side, None, None);
                    reached.merges += u64::from(merged.is_ok());
                    world.editor.branches().switch(here).unwrap();
                }
            }
        }
        // A view often sleeps through several commits before its poll.
        let every = rng.below(3) == 0 || step + 1 == STEPS;
        readers.check(&mut rng, every, &context);
    }
}

#[test]
fn every_view_and_page_walk_matches_a_fresh_read_across_random_histories() {
    let number =
        |name, default| std::env::var(name).map_or(default, |value| value.parse::<u64>().unwrap());
    let (base, seeds) = (number("WORTH_MOVE_BASE", 1), number("WORTH_MOVE_SEEDS", 12));
    let mut reached = Reached::default();
    for seed in base..base + seeds {
        history(seed, &mut reached);
    }
    let Reached {
        moves,
        merges,
        undos,
        switches,
    } = reached;
    assert!([moves, merges, undos, switches].iter().all(|&n| n > 0));
}
