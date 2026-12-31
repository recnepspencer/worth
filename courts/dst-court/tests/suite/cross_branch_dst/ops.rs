//! The operations a cross-branch history is generated from: writes by the
//! administrator (any scope) or the merger (its own scope), link edges,
//! forks veiled or not, and the four gestures that carry rows between
//! branches. Indices are resolved against the world when applied, so a
//! drawn operation never names something that does not exist.

use std::fmt::{self, Display};

use dst_court::Rng;
use worth_query_host::{Acted, BranchId, Error, Run};

use super::super::governed_home::{Edit, Item, Linked, OPEN, SCOPES};
use super::world::{Veil, World};

#[derive(Clone, Copy, Debug)]
pub enum Op {
    Insert {
        branch: usize,
        scope: usize,
        amount: i64,
        merger: bool,
    },
    Edit {
        branch: usize,
        item: usize,
        amount: i64,
        merger: bool,
    },
    Delete {
        branch: usize,
        item: usize,
    },
    Link {
        branch: usize,
        from: usize,
        to: usize,
        unlink: bool,
    },
    Fork {
        from: usize,
        veil: (bool, bool),
    },
    Gesture(Gesture),
}

/// A gesture carrying rows onto `target`, as the merger.
#[derive(Clone, Copy, Debug)]
pub enum Gesture {
    /// A merge of `source`: a fast-forward when the target has not moved.
    Merge { target: usize, source: usize },
    /// A pick of the `back`th newest commit of `source`.
    Pick {
        target: usize,
        source: usize,
        back: usize,
    },
    /// A revert of the `back`th newest commit of the target.
    Revert { target: usize, back: usize },
}

impl Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl Op {
    pub fn draw(rng: &mut Rng) -> Self {
        let any = |rng: &mut Rng| rng.index(64);
        let amount = |rng: &mut Rng| rng.range(1, 999) as i64;
        match rng.weighted(&[14, 16, 2, 8, 4, 14, 8, 6]) {
            0 => Self::Insert {
                branch: any(rng),
                scope: [0, 0, 0, 0, 0, 1, 2][rng.index(7)],
                amount: amount(rng),
                merger: rng.chance(1, 2),
            },
            1 => Self::Edit {
                branch: any(rng),
                item: any(rng),
                amount: amount(rng),
                merger: rng.chance(1, 3),
            },
            2 => Self::Delete {
                branch: any(rng),
                item: any(rng),
            },
            3 => Self::Link {
                branch: any(rng),
                from: any(rng),
                to: any(rng),
                unlink: rng.chance(1, 3),
            },
            4 => Self::Fork {
                from: any(rng),
                veil: (rng.chance(1, 5), rng.chance(1, 5)),
            },
            5 => Self::Gesture(Gesture::Merge {
                target: any(rng),
                source: any(rng),
            }),
            6 => Self::Gesture(Gesture::Pick {
                target: any(rng),
                source: any(rng),
                back: rng.index(4),
            }),
            _ => Self::Gesture(Gesture::Revert {
                target: any(rng),
                back: rng.index(4),
            }),
        }
    }
}

/// The live branch `index` names, modulo the live branches.
pub fn branch(world: &World, index: usize) -> BranchId {
    let branches: Vec<BranchId> = world.branches.keys().copied().collect();
    branches[index % branches.len()]
}

/// Applies a write or a fork; answers its refusal code, if refused.
pub fn write(world: &mut World, op: Op) -> Option<&'static str> {
    let item = |index: usize| world.items[index % world.items.len()].0;
    let outcome: Result<(), Error> = match op {
        Op::Insert {
            branch: at,
            scope,
            amount,
            merger,
        } => {
            let (who, scope) = match merger {
                true => (world.merger, OPEN),
                false => (world.admin, SCOPES[scope]),
            };
            let session = world.on(who, branch(world, at));
            let inserted = session
                .act(Run::fresh(session.principal(), Edit {}), |w, _| {
                    w.in_scope(scope).insert(Item { amount, cost: 0 })
                })
                .and_then(Acted::executed);
            inserted.map(|(item, _)| world.items.push((item, scope)))
        }
        _ if world.items.is_empty() => Ok(()),
        Op::Edit {
            branch: at,
            item: index,
            amount,
            merger,
        } => {
            let who = if merger { world.merger } else { world.admin };
            let session = world.on(who, branch(world, at));
            let id = item(index);
            session
                .act(Run::fresh(session.principal(), Edit {}), |w, _| {
                    w.set(id, Item::AMOUNT, amount)
                })
                .and_then(Acted::executed)
                .map(drop)
        }
        Op::Delete {
            branch: at,
            item: index,
        } => {
            let session = world.on(world.admin, branch(world, at));
            let id = item(index);
            session
                .act(Run::fresh(session.principal(), Edit {}), |w, _| {
                    w.delete(id)
                })
                .and_then(Acted::executed)
                .map(drop)
        }
        Op::Link {
            branch: at,
            from,
            to,
            unlink,
        } => {
            let session = world.on(world.admin, branch(world, at));
            let (from, to) = (item(from), item(to));
            session
                .act(
                    Run::fresh(session.principal(), Edit {}),
                    |w, _| match unlink {
                        true => w.unrelate::<Linked>(from, to),
                        false => w.relate::<Linked>(from, to),
                    },
                )
                .and_then(Acted::executed)
                .map(drop)
        }
        Op::Fork {
            from,
            veil: (read, write),
        } => {
            if world.branches.len() < 5 {
                world.fork(branch(world, from), Veil { read, write });
            }
            Ok(())
        }
        Op::Gesture(_) => unreachable!("a gesture is judged by the oracle"),
    };
    outcome.err().map(|error| error.spec().code)
}
