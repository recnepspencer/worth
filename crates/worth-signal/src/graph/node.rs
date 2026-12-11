//! Node identities and the specifications derived nodes are declared from.
//!
//! A [`FreshNode`] is a pure function of its reads. A [`HistoryNode`] also
//! sees its own previous output, so its output is a fact about its history,
//! not its inputs. An [`AsyncNode`] computes a request from its reads; its
//! output is the result the host reports for that request. The type of the
//! builder enforces the split.

use std::fmt;
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, HeapNodeStore, NodeStore};

use crate::graph::narrow::low_u32;
use crate::graph::obligation::AsyncPolicy;
use crate::graph::reads::{Pending, Reads};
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

/// What must hold before a derived node evaluates.
pub enum Condition<V> {
    /// Evaluate only while `holds` accepts the value of `node`; otherwise
    /// keep the last output and ignore every other input until it does.
    When { node: NodeId, holds: fn(&V) -> bool },
    /// Evaluate only when the temporal combinator lets the clock through.
    Temporal(Temporal),
}

impl<V> Clone for Condition<V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<V> Copy for Condition<V> {}

impl<V> fmt::Debug for Condition<V> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::When { node, .. } => write!(formatter, "When({node})"),
            Self::Temporal(temporal) => write!(formatter, "Temporal({temporal:?})"),
        }
    }
}

type FreshFn<K, V, R, N> = dyn Fn(&mut Reads<'_, K, V, R, N>) -> Result<V, Pending> + Send + Sync;
type HistoryFn<K, V, R, N> =
    dyn Fn(&mut Reads<'_, K, V, R, N>, Option<&V>) -> Result<V, Pending> + Send + Sync;

/// Shared, so a forked graph runs the same computations.
pub(crate) enum Compute<K, V, R, N>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    Fresh(Arc<FreshFn<K, V, R, N>>),
    History(Arc<HistoryFn<K, V, R, N>>),
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>> Clone for Compute<K, V, R, N> {
    fn clone(&self) -> Self {
        match self {
            Self::Fresh(compute) => Self::Fresh(Arc::clone(compute)),
            Self::History(compute) => Self::History(Arc::clone(compute)),
        }
    }
}

/// A row a derived node produces: the row at `key` of `source` is `row`
/// made from the node's settled output and the stamp it last changed at.
pub(crate) struct Produce<K, V, R> {
    pub(crate) source: SourceId,
    pub(crate) key: K,
    pub(crate) row: fn(&V, Stamp) -> Option<R>,
}

/// Everything a derived node is declared with.
pub(crate) struct Derived<K, V, R, N>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) compute: Compute<K, V, R, N>,
    pub(crate) settlement: Settlement,
    pub(crate) within: Option<fn(&V, &V) -> bool>,
    pub(crate) condition: Option<Condition<V>>,
    /// The policy of an async node, whose computation makes its request.
    pub(crate) asynchronous: Option<AsyncPolicy>,
    /// The rows this node produces, shared by every fork of the schema.
    pub(crate) produces: Arc<Vec<Produce<K, V, R>>>,
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>> Clone for Derived<K, V, R, N> {
    fn clone(&self) -> Self {
        Self {
            compute: self.compute.clone(),
            settlement: self.settlement,
            within: self.within,
            condition: self.condition,
            asynchronous: self.asynchronous,
            produces: Arc::clone(&self.produces),
        }
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>> Derived<K, V, R, N> {
    pub(crate) fn mode(&self) -> EvaluationMode {
        match (&self.compute, self.asynchronous) {
            (_, Some(_)) => EvaluationMode::Async,
            (Compute::Fresh(_), None) => EvaluationMode::Fresh,
            (Compute::History(_), None) => EvaluationMode::HistoryDependent,
        }
    }
}

/// A derived node, ready to add to a graph.
pub struct NodeSpec<K, V, R = Stamp, N = HeapNodeStore>(pub(crate) Derived<K, V, R, N>)
where
    N: NodeStore<K, R, CountAndMaxStamp>;

/// A pure derived node: its output is a function of what it reads.
pub struct FreshNode<K, V, R = Stamp, N = HeapNodeStore>(Derived<K, V, R, N>)
where
    N: NodeStore<K, R, CountAndMaxStamp>;

/// A derived node that also sees its own previous output.
pub struct HistoryNode<K, V, R = Stamp, N = HeapNodeStore>(Derived<K, V, R, N>)
where
    N: NodeStore<K, R, CountAndMaxStamp>;

/// A node whose output comes from outside the graph. Its computation makes
/// a request from its reads; while any node reads it, the graph asks the
/// host to run attempts on that request under its policy, and serves the
/// result the host reports. Readers see it through
/// [`Reads::serving`](crate::Reads::serving).
pub struct AsyncNode<K, V, R = Stamp, N = HeapNodeStore>(Derived<K, V, R, N>)
where
    N: NodeStore<K, R, CountAndMaxStamp>;

macro_rules! node_builder {
    ($builder:ident) => {
        impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>> $builder<K, V, R, N> {
            /// Settle only when read, not after every commit.
            pub fn lazy(mut self) -> Self {
                self.0.settlement = Settlement::Lazy;
                self
            }

            /// Treat outputs `within` accepts against the last output beyond
            /// tolerance as unchanged for readers that ask for tolerance.
            /// Exact readers still see every change.
            pub fn within(mut self, within: fn(&V, &V) -> bool) -> Self {
                self.0.within = Some(within);
                self
            }

            /// Evaluate only when `condition` lets it.
            pub fn gated(mut self, condition: Condition<V>) -> Self {
                self.0.condition = Some(condition);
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
            pub fn produces(
                mut self,
                source: SourceId,
                key: K,
                row: fn(&V, Stamp) -> Option<R>,
            ) -> Self {
                // A builder owns its declaration alone until it is added.
                if let Some(produces) = Arc::get_mut(&mut self.0.produces) {
                    produces.push(Produce { source, key, row });
                }
                self
            }
        }

        impl<K, V, R, N> From<$builder<K, V, R, N>> for NodeSpec<K, V, R, N>
        where
            N: NodeStore<K, R, CountAndMaxStamp>,
        {
            fn from(builder: $builder<K, V, R, N>) -> Self {
                NodeSpec(builder.0)
            }
        }
    };
}

node_builder!(FreshNode);
node_builder!(HistoryNode);

fn derived<K, V, R, N>(compute: Compute<K, V, R, N>) -> Derived<K, V, R, N>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    Derived {
        compute,
        settlement: Settlement::Eager,
        within: None,
        condition: None,
        asynchronous: None,
        produces: Arc::new(Vec::new()),
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>> FreshNode<K, V, R, N> {
    pub fn new<F>(compute: F) -> Self
    where
        F: Fn(&mut Reads<'_, K, V, R, N>) -> Result<V, Pending> + Send + Sync + 'static,
    {
        Self(derived(Compute::Fresh(Arc::new(compute))))
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>> HistoryNode<K, V, R, N> {
    /// `compute` receives the node's previous output, if any.
    pub fn new<F>(compute: F) -> Self
    where
        F: Fn(&mut Reads<'_, K, V, R, N>, Option<&V>) -> Result<V, Pending> + Send + Sync + 'static,
    {
        Self(derived(Compute::History(Arc::new(compute))))
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>> AsyncNode<K, V, R, N> {
    pub fn new<F>(policy: AsyncPolicy, request: F) -> Self
    where
        F: Fn(&mut Reads<'_, K, V, R, N>) -> Result<V, Pending> + Send + Sync + 'static,
    {
        Self(Derived {
            asynchronous: Some(policy),
            ..derived(Compute::Fresh(Arc::new(request)))
        })
    }
}

impl<K, V, R, N> From<AsyncNode<K, V, R, N>> for NodeSpec<K, V, R, N>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    fn from(node: AsyncNode<K, V, R, N>) -> Self {
        NodeSpec(node.0)
    }
}
