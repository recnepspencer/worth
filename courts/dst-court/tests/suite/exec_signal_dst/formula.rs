//! Node formulas as data, so one definition drives both the real graph
//! (through `Reads`, with dynamic, data-dependent reads) and the cold
//! from-scratch oracle (a direct recursive evaluation over the model).

use std::sync::Arc;

use dst_court::{Fault, FaultNodeStore, Rng};
use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Stamped};
use worth_signal::{AspectMask, FreshNode, NodeId, Reads, RecipeId, SourceId};

pub const KEYS: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub value: i64,
    pub stamp: Stamp,
}

impl Stamped for Cell {
    fn stamp(&self) -> Stamp {
        self.stamp
    }
}

pub type Store = FaultNodeStore<u64, Cell, CountAndMaxStamp>;
pub type SignalReads<'g> = Reads<'g, u64, i64, Cell, Store>;

/// What a derived node computes, over node indices of its own fork.
#[derive(Clone, Debug)]
pub enum Formula {
    Sum(Vec<usize>),
    /// Pointer chase: the selector's value picks which target is read.
    Chase {
        selector: usize,
        targets: Vec<usize>,
    },
    /// Branch switch on a node's parity.
    Switch {
        condition: usize,
        even: usize,
        odd: usize,
    },
    /// Early cutoff: changes outside the band do not propagate.
    Clamp {
        of: usize,
        low: i64,
        high: i64,
    },
    /// A row picked by a node's value.
    Row {
        key_from: usize,
    },
    /// The sum of a key range.
    Scan {
        low: u64,
        high: u64,
    },
}

impl Formula {
    /// Every node index the formula may read, on any path.
    pub fn reads(&self) -> Vec<usize> {
        match self {
            Formula::Sum(of) => of.clone(),
            Formula::Chase { selector, targets } => [vec![*selector], targets.clone()].concat(),
            Formula::Switch {
                condition,
                even,
                odd,
            } => vec![*condition, *even, *odd],
            Formula::Clamp { of, .. } => vec![*of],
            Formula::Row { key_from } => vec![*key_from],
            Formula::Scan { .. } => Vec::new(),
        }
    }

    pub fn random(rng: &mut Rng, live: &[usize]) -> Self {
        let pick = |rng: &mut Rng| *rng.pick(live).expect("a pick from a non-empty pool");
        match rng.index(6) {
            0 => Formula::Sum((0..rng.range(1, 3)).map(|_| pick(rng)).collect()),
            1 => Formula::Chase {
                selector: pick(rng),
                targets: (0..rng.range(1, 4)).map(|_| pick(rng)).collect(),
            },
            2 => Formula::Switch {
                condition: pick(rng),
                even: pick(rng),
                odd: pick(rng),
            },
            3 => {
                let low = rng.range(0, 20) as i64 - 10;
                Formula::Clamp {
                    of: pick(rng),
                    low,
                    high: low + rng.range(0, 12) as i64,
                }
            }
            4 => Formula::Row {
                key_from: pick(rng),
            },
            _ => {
                let low = rng.below(KEYS);
                Formula::Scan {
                    low,
                    high: rng.range(low, KEYS - 1),
                }
            }
        }
    }
}

/// Where a formula's reads come from.
pub trait Env {
    type Stop;
    fn node(&mut self, index: usize) -> Result<i64, Self::Stop>;
    fn row(&mut self, key: u64) -> Result<Option<i64>, Self::Stop>;
    fn scan(&mut self, low: u64, high: u64) -> Result<i64, Self::Stop>;
}

pub fn eval<E: Env>(formula: &Formula, env: &mut E) -> Result<i64, E::Stop> {
    Ok(match formula {
        Formula::Sum(of) => {
            let mut total = 0_i64;
            for index in of {
                total = total.wrapping_add(env.node(*index)?);
            }
            total
        }
        Formula::Chase { selector, targets } => {
            let pick = env.node(*selector)?.rem_euclid(targets.len() as i64) as usize;
            env.node(targets[pick])?.wrapping_mul(3).wrapping_add(1)
        }
        Formula::Switch {
            condition,
            even,
            odd,
        } => {
            if env.node(*condition)? % 2 == 0 {
                env.node(*even)?
            } else {
                env.node(*odd)?.wrapping_neg()
            }
        }
        Formula::Clamp { of, low, high } => env.node(*of)?.clamp(*low, *high),
        Formula::Row { key_from } => {
            let key = env.node(*key_from)?.rem_euclid(KEYS as i64) as u64;
            env.row(key)?
                .map_or(-7, |value| value.wrapping_add(key as i64))
        }
        Formula::Scan { low, high } => env.scan(*low, *high)?,
    })
}

/// The graph's view: node reads by id, rows through the cold source.
struct SignalEnv<'r, 'g> {
    reads: &'r mut SignalReads<'g>,
    ids: &'r [NodeId],
    source: SourceId,
    aspect: AspectMask,
}

impl Env for SignalEnv<'_, '_> {
    type Stop = worth_signal::Pending;
    fn node(&mut self, index: usize) -> Result<i64, Self::Stop> {
        self.reads.get(self.ids[index]).copied()
    }
    fn row(&mut self, key: u64) -> Result<Option<i64>, Self::Stop> {
        Ok(self
            .reads
            .row(self.source, &key, self.aspect)?
            .map(|cell| cell.value))
    }
    fn scan(&mut self, low: u64, high: u64) -> Result<i64, Self::Stop> {
        let mut total = 0_i64;
        self.reads.scan(self.source, &low..=&high, |_, cell| {
            total = total.wrapping_add(cell.value)
        })?;
        Ok(total)
    }
}

/// The node to declare for `formula`; `ids` maps every index it reads.
pub fn node(
    formula: Formula,
    ids: Arc<Vec<NodeId>>,
    source: SourceId,
    aspect: AspectMask,
    memo: Option<RecipeId>,
) -> FreshNode<u64, i64, Cell, Store> {
    let fresh = FreshNode::new(move |reads: &mut SignalReads<'_>| {
        eval(
            &formula,
            &mut SignalEnv {
                reads,
                ids: &ids,
                source,
                aspect,
            },
        )
    });
    match memo {
        Some(recipe) => fresh.memoized(recipe),
        None => fresh,
    }
}

/// The store error a graph reports for a failed row load.
pub type GraphError = worth_signal::Error<Fault>;
