//! Node identities and the declarations installed in the shared graph schema.

use std::fmt;
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, HeapNodeStore, NodeStore, RegionLaw};

use crate::graph::narrow::low_u32;
use crate::graph::obligation::AsyncPolicy;
use crate::graph::reads::{Pending, Reads};
use crate::graph::regions::NoRegions;
use crate::graph::source::SourceId;
use crate::time::Temporal;

/// A node of a [`Graph`](crate::Graph): an input or a derived value.
///
/// An id names one node for as long as it lives. A removed node's slot may
/// be reused by a later node, under a new generation, so an id kept from
/// before the removal is refused rather than taken for the newcomer.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

impl NodeId {
    pub(crate) fn new(index: usize, generation: u32) -> Self {
        Self {
            index: low_u32(index),
            generation,
        }
    }

    pub(crate) fn index(self) -> usize {
        worth_id::u32_to_usize(self.index)
    }

    pub(crate) fn generation(self) -> u32 {
        self.generation
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.generation {
            0 => write!(formatter, "node {}", self.index),
            generation => write!(formatter, "node {} (reuse {generation})", self.index),
        }
    }
}

/// When a derived node is brought up to date.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Settlement {
    /// By [`Graph::settle_eager`](crate::Graph::settle_eager), after every
    /// commit that may change it.
    #[default]
    Eager,
    /// Only when read.
    Lazy,
}

/// What a derived node's output is a function of.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvaluationMode {
    /// Its reads alone: equal reads give an equal output, wherever it runs.
    Fresh,
    /// Its reads and its own previous output.
    HistoryDependent,
    /// The result the host reports for the request its reads make.
    Async,
}

pub(super) type Predicate<V> = (NodeId, fn(&V) -> bool);

pub(super) enum Timing<V> {
    Fixed(Temporal),
    At(NodeId, fn(&V) -> crate::Tick),
}

impl<V> Copy for Timing<V> {}
impl<V> Clone for Timing<V> {
    fn clone(&self) -> Self {
        *self
    }
}

pub(super) type FreshFn<K, V, R, N, G> =
    dyn Fn(&mut Reads<'_, K, V, R, N, G>) -> Result<V, Pending> + Send + Sync;
type HistoryFn<K, V, R, N, G> =
    dyn Fn(&mut Reads<'_, K, V, R, N, G>, Option<&V>) -> Result<V, Pending> + Send + Sync;

/// Shared, so a forked graph runs the same computations.
pub(crate) enum Compute<K, V, R, N, G: RegionLaw>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    Fresh(Arc<FreshFn<K, V, R, N, G>>),
    History(Arc<HistoryFn<K, V, R, N, G>>),
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Clone for Compute<K, V, R, N, G> {
    fn clone(&self) -> Self {
        match self {
            Self::Fresh(compute) => Self::Fresh(Arc::clone(compute)),
            Self::History(compute) => Self::History(Arc::clone(compute)),
        }
    }
}

/// A row a derived node produces: the row at `key` of `source` is `row`
/// made from the node's settled output and the stamp it last changed at.
pub(super) struct Produce<K, V, R> {
    pub(crate) source: SourceId,
    pub(crate) key: K,
    pub(crate) row: fn(&V, Stamp) -> Option<R>,
}

/// Everything a derived node is declared with.
pub(crate) struct Derived<K, V, R, N, G: RegionLaw>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) compute: Compute<K, V, R, N, G>,
    pub(crate) settlement: Settlement,
    pub(crate) within: Option<fn(&V, &V) -> bool>,
    pub(super) predicate: Option<Predicate<V>>,
    pub(super) temporal: Option<Timing<V>>,
    /// The policy of an async node, whose computation makes its request.
    pub(crate) asynchronous: Option<AsyncPolicy>,
    /// The rows this node produces, shared by every fork of the schema.
    pub(super) produces: Arc<Vec<Produce<K, V, R>>>,
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Clone for Derived<K, V, R, N, G> {
    fn clone(&self) -> Self {
        Self {
            compute: self.compute.clone(),
            settlement: self.settlement,
            within: self.within,
            predicate: self.predicate,
            temporal: self.temporal,
            asynchronous: self.asynchronous,
            produces: Arc::clone(&self.produces),
        }
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Derived<K, V, R, N, G> {
    pub(crate) fn mode(&self) -> EvaluationMode {
        match (&self.compute, self.asynchronous) {
            (_, Some(_)) => EvaluationMode::Async,
            (Compute::Fresh(_), None) => EvaluationMode::Fresh,
            (Compute::History(_), None) => EvaluationMode::HistoryDependent,
        }
    }
}

/// A derived node, ready to add to a graph.
pub struct NodeSpec<K, V, R = Stamp, N = HeapNodeStore, G: RegionLaw = NoRegions>(
    pub(super) Option<Derived<K, V, R, N, G>>,
)
where
    N: NodeStore<K, R, CountAndMaxStamp>;

/// A declaration computed solely from tracked inputs.
pub enum Pure {}
/// A declaration that also reads its last published value.
pub enum History {}
/// A declaration preparing owned requests for the host.
pub enum External {}

/// A computed signal. Pick [derive](Self::derive), [history](Self::history)
/// or [request](Self::request) and add the declaration with [Graph::add](crate::Graph::add).
///
/// One [predicate](Self::when) and one [pace](Self::pace) or [boundary](Self::at)
/// can be combined in either order. Repeating an axis causes [Error::DuplicateGate](crate::Error::DuplicateGate)
/// at registration. Closing the predicate drops the body reads and resets
/// relative time. While pacing, the evaluator may run to track reads before
/// the graph publishes a value or issues a request.
pub struct Signal<K, V, R = Stamp, N = HeapNodeStore, G: RegionLaw = NoRegions, M = Pure>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    spec: Derived<K, V, R, N, G>,
    duplicate: bool,
    mode: std::marker::PhantomData<M>,
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Signal<K, V, R, N, G> {
    pub fn derive<F>(compute: F) -> Self
    where
        F: Fn(&mut Reads<'_, K, V, R, N, G>) -> Result<V, Pending> + Send + Sync + 'static,
    {
        Signal::new(Compute::Fresh(Arc::new(compute)), None)
    }

    pub fn history<F>(compute: F) -> Signal<K, V, R, N, G, History>
    where
        F: Fn(&mut Reads<'_, K, V, R, N, G>, Option<&V>) -> Result<V, Pending>
            + Send
            + Sync
            + 'static,
    {
        Signal::new(Compute::History(Arc::new(compute)), None)
    }

    /// Prepare synchronously. Only an owned request crosses the driver boundary.
    pub fn request<F>(policy: AsyncPolicy, compute: F) -> Signal<K, V, R, N, G, External>
    where
        F: Fn(&mut Reads<'_, K, V, R, N, G>) -> Result<V, Pending> + Send + Sync + 'static,
    {
        Signal::new(Compute::Fresh(Arc::new(compute)), Some(policy))
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, M, G: RegionLaw> Signal<K, V, R, N, G, M> {
    fn new(compute: Compute<K, V, R, N, G>, asynchronous: Option<AsyncPolicy>) -> Self {
        Self {
            spec: Derived {
                compute,
                asynchronous,
                settlement: Settlement::Eager,
                within: None,
                predicate: None,
                temporal: None,
                produces: Arc::new(Vec::new()),
            },
            duplicate: false,
            mode: std::marker::PhantomData,
        }
    }

    /// Observe this exact read before any timing or body reads.
    pub fn when(mut self, node: NodeId, holds: fn(&V) -> bool) -> Self {
        self.duplicate |= self.spec.predicate.replace((node, holds)).is_some();
        self
    }

    /// Apply one temporal policy alongside the optional predicate.
    pub fn pace(self, policy: Temporal) -> Self {
        self.timed(Timing::Fixed(policy))
    }

    /// Follow a changing absolute boundary. Shares the time axis with pace.
    pub fn at(self, source: NodeId, extract: fn(&V) -> crate::Tick) -> Self {
        self.timed(Timing::At(source, extract))
    }

    fn timed(mut self, timing: Timing<V>) -> Self {
        self.duplicate |= self.spec.temporal.replace(timing).is_some();
        self
    }

    /// Settle only when read, not after every commit.
    pub fn lazy(mut self) -> Self {
        self.spec.settlement = Settlement::Lazy;
        self
    }

    /// Treat outputs `within` accepts against the last output beyond
    /// tolerance as unchanged for readers that ask for tolerance.
    /// Exact readers still see every change.
    pub fn within(mut self, within: fn(&V, &V) -> bool) -> Self {
        self.spec.within = Some(within);
        self
    }

    /// Produces the row at `key` of `source`: `row` makes it from
    /// this node's settled output and the stamp that output last
    /// changed at, `None` for no row. Every read of that key, by
    /// [`Reads::row`] or within a [`Reads::scan`], reads this node
    /// instead of the source's snapshot: it waits while this node
    /// is dirty and sees its output the moment it settles, so a
    /// chain of producers of any depth settles in one pass. Adding
    /// the node refuses a key another node already produces with
    /// [`Error::DuplicateObligation`](crate::Error::DuplicateObligation).
    pub fn produces(mut self, source: SourceId, key: K, row: fn(&V, Stamp) -> Option<R>) -> Self {
        // A builder owns its declaration alone until it is added.
        if let Some(produces) = Arc::get_mut(&mut self.spec.produces) {
            produces.push(Produce { source, key, row });
        }
        self
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, M, G: RegionLaw> From<Signal<K, V, R, N, G, M>>
    for NodeSpec<K, V, R, N, G>
{
    fn from(signal: Signal<K, V, R, N, G, M>) -> Self {
        Self((!signal.duplicate).then_some(signal.spec))
    }
}
