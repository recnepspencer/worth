//! One invocation over a pinned, homogeneous relation. The installed
//! question owner supplies prior evidence and receives replacements. No
//! cache, publication or authority survives in this driver.
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::EntityId;
use worth_value::{
    encode_column, summary_wire_bound, FoldDisclosure, FoldLaw, FoldMode, GraphBreach, Reduced,
    WorthSummary,
};

use crate::kernel::{
    admit_fold, check_order, fold_apply, fold_field, fold_target, kahn, MAX_BATCH,
};
use crate::walks::{breadth_first, Adjacency};
use crate::{EdgeDirection, Error, RelationDecl, RowKey, WalkLimit};

/// Platform input from one placement. Visibility is independent of the
/// decision on the declared node fields. Protected values stay on this side
/// of the driver and never enter reader-scoped callbacks.
// v2-guard: plain-data
pub struct FoldNode<R, E> {
    pub visible: bool,
    pub readable: bool,
    pub row: R,
    pub lines: Vec<FoldLine<E>>,
}

/// An identified line has its own ID. A plain line orders by target.
// v2-guard: plain-data
pub struct FoldLine<E> {
    pub id: Option<EntityId>,
    pub target: EntityId,
    pub readable: bool,
    pub row: E,
}

/// A single installed question's observations and result. A line records
/// the child's answer, never the child's evidence or a recursive reference.
/// Hidden targets leave no keys here, only the optional denial bit.
pub struct FoldEvidence<L: FoldLaw> {
    inputs: Inputs<L::Node, L::Edge, L::Summary>,
    answer: Arc<Reduced<L::Summary>>,
}

#[derive(PartialEq)]
struct Inputs<N, E, S> {
    row: Option<N>,
    blocked: bool,
    lines: Vec<Operand<E, S>>,
}

#[derive(PartialEq)]
struct Operand<E, S> {
    id: EntityId,
    target: EntityId,
    line: Option<E>,
    child: Arc<Reduced<S>>,
}

struct AdjacencyRow<'a, E> {
    blocked: bool,
    lines: BTreeMap<EntityId, &'a FoldLine<E>>,
}

struct Discovery<'a, R, E> {
    relation: &'a RelationDecl,
    nodes: &'a BTreeMap<EntityId, FoldNode<R, E>>,
    rows: BTreeMap<EntityId, AdjacencyRow<'a, E>>,
    withheld: bool,
    release: bool,
}

const MISSING: Error = Error::Schema("incomplete relation fold input");

impl<R, E> Adjacency for Discovery<'_, R, E> {
    type Fault = Error;

    fn admits(&mut self, id: EntityId) -> Result<bool, Error> {
        // The caller admits the root. scan admits every subsequent hop.
        Ok(self.nodes.contains_key(&id))
    }

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        let id = range.start().entity();
        let node = self.nodes.get(&id).ok_or(MISSING)?;
        let mut row = AdjacencyRow {
            blocked: false,
            lines: BTreeMap::new(),
        };
        for line in &node.lines {
            let visible = self
                .nodes
                .get(&line.target)
                .is_some_and(|child| child.visible);
            let decision = fold_target(
                self.withheld,
                self.release,
                visible,
                self.rows.contains_key(&line.target),
                row.blocked,
            );
            row.blocked = decision.blocked;
            if decision.retain {
                if line.target.table() != self.relation.to()
                    || !self.nodes.contains_key(&line.target)
                {
                    return Err(MISSING);
                }
                let key = match (self.relation.identified(), line.id) {
                    (Some(_), Some(key)) => key,
                    (None, None) => line.target,
                    _ => return Err(Error::Schema("relation fold line identity mismatch")),
                };
                if row.lines.insert(key, line).is_some() {
                    return Err(Error::Law {
                        law: GraphBreach::Uniqueness,
                        entity: id,
                    });
                }
            }
            if decision.enqueue {
                each(line.target);
            }
        }
        self.rows.insert(id, row);
        Ok(())
    }
}

impl<R, E> Discovery<'_, R, E> {
    /// BFS distance alone cannot order a cross-edge or a shortcut. Use
    /// the checked Kahn order as a stack, popping children before parents.
    fn stack(&mut self, root: EntityId) -> Result<Vec<EntityId>, Error> {
        let walk = breadth_first(
            self,
            (self.relation.kind(), EdgeDirection::Out),
            &[root],
            (WalkLimit::UNBOUNDED, None),
        )?;
        let ids = walk.steps();
        let positions: BTreeMap<_, _> = ids
            .iter()
            .enumerate()
            .map(|(i, &(_, id))| (id, i))
            .collect();
        let mut offsets = vec![0];
        let mut targets = Vec::new();
        for (_, id) in ids {
            for line in self.rows.get(id).ok_or(MISSING)?.lines.values() {
                targets.push(*positions.get(&line.target).ok_or(MISSING)?);
            }
            offsets.push(targets.len());
        }
        if ids.len() > MAX_BATCH || targets.len() > MAX_BATCH {
            return Err(Error::Schema(
                "relation fold exceeds topological batch capacity",
            ));
        }
        let (order, _) = kahn(&offsets, &targets, ids.len())
            .filter(|(order, _)| check_order(&offsets, &targets, ids.len(), order))
            .ok_or(Error::Law {
                law: GraphBreach::Acyclicity,
                entity: root,
            })?;
        order
            .into_iter()
            .map(|i| ids.get(i).map(|&(_, id)| id).ok_or(MISSING))
            .collect()
    }

    fn inputs<N, S>(
        &self,
        id: EntityId,
        project: impl FnOnce(&R) -> N,
        answers: &BTreeMap<EntityId, Arc<Reduced<S>>>,
    ) -> Result<Inputs<N, E, S>, Error>
    where
        E: Clone,
    {
        let node = self.nodes.get(&id).ok_or(MISSING)?;
        let row = self.rows.get(&id).ok_or(MISSING)?;
        let mut lines = Vec::with_capacity(row.lines.len());
        for (&key, line) in &row.lines {
            lines.push(Operand {
                id: key,
                target: line.target,
                line: fold_field(self.release, line.readable).then(|| line.row.clone()),
                child: Arc::clone(answers.get(&line.target).ok_or(MISSING)?),
            });
        }
        Ok(Inputs {
            row: fold_field(self.release, node.readable).then(|| project(&node.row)),
            blocked: row.blocked,
            lines,
        })
    }
}

/// Stateless traversal for one root and declaration. Only trusted platform
/// code supplies field decisions, projection, and installed question storage.
pub struct RelationFold<'a, L> {
    relation: &'a RelationDecl,
    root: EntityId,
    law: PhantomData<L>,
}

impl<'a, L: FoldDisclosure> RelationFold<'a, L>
where
    L::Node: Clone + Eq,
    L::Edge: Clone + Eq,
{
    const RELEASE: bool = matches!(L::MODE, FoldMode::Releases { .. });
    const WITHHELD: bool = matches!(L::MODE, FoldMode::WithheldTargets { .. });

    /// Bind a homogeneous acyclic declaration. A wide summary is valid
    /// for a reader fold, but cannot be released.
    ///
    /// ```compile_fail,E0080
    /// use worth_id::{EntityId, TableId};
    /// use worth_relational::{RelationDecl, RelationFold};
    /// use worth_value::{ExactSum, FoldDisclosure, FoldLaw, FoldMode, GraphLaw};
    /// struct Inventory;
    /// impl FoldLaw for Inventory {
    ///     type Node = i64;
    ///     type Edge = ();
    ///     type Summary = ExactSum<u8>;
    ///     fn node(n: i64) -> Self::Summary { ExactSum::of(n) }
    /// }
    /// impl FoldDisclosure for Inventory {
    ///     const MODE: FoldMode = FoldMode::Releases { reason: "publish totals" };
    /// }
    /// let table = TableId::new(1);
    /// let decl = RelationDecl::new(1, table, table).law(GraphLaw::Acyclic);
    /// let _ = RelationFold::<Inventory>::new(&decl, EntityId::new(table, 0, 0));
    /// ```
    pub fn new(relation: &'a RelationDecl, root: EntityId) -> Result<Self, Error> {
        const {
            assert!(
                admit_fold(
                    Self::WITHHELD,
                    Self::RELEASE,
                    summary_wire_bound::<L::Summary>()
                ),
                "released fold summary must fit in 8 wire bytes"
            );
        }
        if !relation.acyclic()
            || relation.from() != relation.to()
            || root.table() != relation.from()
        {
            return Err(Error::Schema(
                "fold requires an acyclic relation on one table",
            ));
        }
        if let FoldMode::Releases { reason } | FoldMode::WithheldTargets { reason } = L::MODE
            && reason.trim().is_empty()
        {
            return Err(Error::Schema("fold disclosure requires a reason"));
        }
        Ok(Self {
            relation,
            root,
            law: PhantomData,
        })
    }

    /// Settle one authorized key, or return the same absence for a denied
    /// key and an invisible root. Use Some(&()) for an unkeyed fold. The
    /// projection selects that key's fields, including the neutral input on
    /// a sparse miss. There is no operation here to discover or list keys.
    /// Only the returned answer is reader-facing. Stage receives internal
    /// evidence after the complete candidate has passed all checks.
    pub fn settle<'p, R, K>(
        &self,
        nodes: &BTreeMap<EntityId, FoldNode<R, L::Edge>>,
        key: Option<&K>,
        project: impl Fn(&R, &K) -> L::Node,
        mut prior: impl FnMut(EntityId) -> Option<&'p FoldEvidence<L>>,
        mut stage: impl FnMut(EntityId, FoldEvidence<L>),
    ) -> Result<Option<Reduced<L::Summary>>, Error> {
        let Some(key) = key.filter(|_| nodes.get(&self.root).is_some_and(|r| r.visible)) else {
            return Ok(None);
        };
        let mut graph = Discovery {
            relation: self.relation,
            nodes,
            rows: BTreeMap::new(),
            withheld: Self::WITHHELD,
            release: Self::RELEASE,
        };
        let mut stack = graph.stack(self.root)?;
        let mut answers = BTreeMap::new();
        let mut replacements = Vec::new();
        while let Some(id) = stack.pop() {
            let inputs = graph.inputs(id, |row| project(row, key), &answers)?;
            let answer = if let Some(hit) = prior(id).filter(|old| old.inputs == inputs) {
                Arc::clone(&hit.answer)
            } else {
                let answer = Arc::new(Self::evaluate(&inputs)?);
                replacements.push((
                    id,
                    FoldEvidence {
                        inputs,
                        answer: Arc::clone(&answer),
                    },
                ));
                answer
            };
            answers.insert(id, answer);
        }
        let result = answers.get(&self.root).ok_or(MISSING)?.as_ref().clone();
        for (id, record) in replacements {
            stage(id, record);
        }
        Ok(Some(result))
    }

    fn evaluate(
        inputs: &Inputs<L::Node, L::Edge, L::Summary>,
    ) -> Result<Reduced<L::Summary>, Error> {
        if !fold_apply(
            inputs.row.is_some() && !inputs.blocked,
            inputs.lines.iter().all(|op| op.line.is_some()),
            inputs
                .lines
                .iter()
                .all(|op| matches!(*op.child, Reduced::Complete(_))),
        ) {
            return Ok(Reduced::Undisclosed);
        }
        let mut value = L::node(inputs.row.clone().ok_or(MISSING)?);
        for operand in &inputs.lines {
            let Reduced::Complete(child) = operand.child.as_ref() else {
                return Err(MISSING);
            };
            let edge = L::edge(operand.line.clone().ok_or(MISSING)?, child);
            value = value.combine(&edge);
        }
        if Self::RELEASE {
            // A dishonest bound or out-of-band state must not widen the
            // release. Only the decoded, canonical payload crosses it.
            let bytes = encode_column(&value).map_err(|_| Error::ReleaseUnavailable)?;
            if bytes.as_bytes().len() > size_of::<u64>() + L::Summary::MAX_WIRE_BYTES {
                return Err(Error::ReleaseUnavailable);
            }
            value = bytes.decode().map_err(|_| Error::ReleaseUnavailable)?;
        }
        Ok(Reduced::Complete(value))
    }
}
