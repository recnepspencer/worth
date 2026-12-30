//! One invocation over a pinned, homogeneous relation. The installed
//! question owner answers each node from its evidence. No cache,
//! publication or authority survives in this driver.
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::ReadView;
use worth_authz::DisclosedOptional;
use worth_exec::{ChargedBytes, Work};
use worth_id::{usize_to_u64, Derivation, Domain, EntityId, SchemaAspectId};
use worth_value::Value;
use worth_value::{
    encode_column, summary_wire_bound, FoldDisclosure, FoldMode, GraphBreach, Reduced, WorthSummary,
};

use crate::kernel::{
    admit_fold, check_order, fold_apply, fold_binding, fold_field, fold_payload, fold_present,
    fold_public_error, fold_target, kahn, MAX_BATCH,
};
use crate::walks::{breadth_first, Adjacency};
use crate::{
    DerivedDecl, EdgeDirection, Error, FoldLine, FoldNode, RelationDecl, RowKey, Unproduced,
    WalkLimit,
};

/// A single installed question's observations and result. A line records
/// the child's answer, never the child's evidence or a recursive reference.
/// Hidden targets leave no keys here, only the optional denial bit.
#[derive(PartialEq)]
pub struct FoldEvidence<N, E, S> {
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

struct AdjacencyRow<N, E> {
    row: Option<N>,
    blocked: bool,
    lines: BTreeMap<EntityId, (EntityId, Option<E>)>,
}

struct Discovery<'a, N, E, Load> {
    relation: &'a RelationDecl,
    rows: BTreeMap<EntityId, AdjacencyRow<N, E>>,
    load: Load,
}

const MISSING: Error = Error::Schema("incomplete relation fold input");

impl<N, E, Load> Adjacency for Discovery<'_, N, E, Load>
where
    Load: FnMut(EntityId) -> Result<AdjacencyRow<N, E>, Error>,
{
    type Fault = Error;
    fn admits(&mut self, _: EntityId) -> Result<bool, Error> {
        // The source checks every target before adding it to the frontier.
        Ok(true)
    }
    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        let id = range.start().entity();
        let row = (self.load)(id)?;
        for (target, _) in row.lines.values() {
            if fold_target(false, false, true, self.rows.contains_key(target), false).enqueue {
                each(*target);
            }
        }
        self.rows.insert(id, row);
        Ok(())
    }
}

impl<N, E, Load> Discovery<'_, N, E, Load>
where
    Load: FnMut(EntityId) -> Result<AdjacencyRow<N, E>, Error>,
{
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
            for (target, _) in self.rows.get(id).ok_or(MISSING)?.lines.values() {
                targets.push(*positions.get(target).ok_or(MISSING)?);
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

    fn settle<S, Fault: From<Error>>(
        &mut self,
        root: EntityId,
        mut resolve: impl FnMut(EntityId, FoldEvidence<N, E, S>) -> Result<Arc<Reduced<S>>, Fault>,
    ) -> Result<Arc<Reduced<S>>, Fault> {
        let mut stack = self.stack(root)?;
        let mut answers = BTreeMap::new();
        while let Some(id) = stack.pop() {
            let row = self.rows.remove(&id).ok_or(MISSING)?;
            let mut lines = Vec::with_capacity(row.lines.len());
            for (key, (target, line)) in row.lines {
                lines.push(Operand {
                    id: key,
                    target,
                    line,
                    child: Arc::clone(answers.get(&target).ok_or(MISSING)?),
                });
            }
            let answer = resolve(
                id,
                FoldEvidence {
                    row: row.row,
                    blocked: row.blocked,
                    lines,
                },
            )?;
            answers.insert(id, answer);
        }
        Ok(answers.remove(&root).ok_or(MISSING)?)
    }
}

/// Stateless traversal for one root and declaration. Only trusted platform
/// code supplies field decisions, projection, and installed question storage.
pub struct RelationFold<'a, L> {
    relation: &'a RelationDecl,
    root: EntityId,
    law: PhantomData<L>,
}

impl<'a, L: FoldDisclosure> RelationFold<'a, L> {
    const RELEASE: bool = matches!(L::MODE, FoldMode::Releases { .. });
    const WITHHELD: bool = matches!(L::MODE, FoldMode::WithheldTargets { .. });

    /// Bind a homogeneous acyclic declaration. A wide summary is valid
    /// for a reader fold, but cannot be released.
    ///
    /// ```compile_fail,E0080
    /// use worth_id::{EntityId, TableId};
    /// use worth_relational::{RelationDecl, RelationFold};
    /// use worth_value::{ExactSum, FoldDisclosure, FoldLaw, FoldTypes, FoldMode, GraphLaw};
    /// struct Inventory;
    /// impl FoldTypes for Inventory {
    ///     type Node = i64;
    ///     type Edge = ();
    ///     type Summary = ExactSum<u8>;
    /// }
    /// impl FoldLaw for Inventory {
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
        if !fold_binding(
            relation.acyclic(),
            relation.from() == relation.to(),
            root.table() == relation.from(),
        ) {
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

    /// Settle the root over the nodes `load` returns, children first. The
    /// resolver sees each node's evidence once and nothing the declared
    /// mode keeps back.
    pub fn settle<N, E, Fault: From<Error>>(
        &self,
        mut load: impl FnMut(EntityId) -> Result<FoldNode<N, E>, Error>,
        resolve: impl FnMut(
            EntityId,
            FoldEvidence<N, E, L::Summary>,
        ) -> Result<Arc<Reduced<L::Summary>>, Fault>,
    ) -> Result<Reduced<L::Summary>, Fault> {
        let mut graph = Discovery {
            relation: self.relation,
            rows: BTreeMap::new(),
            load: |id| self.admit(id, load(id)?),
        };
        match graph.settle(self.root, resolve) {
            Ok(answer) => Ok(answer.as_ref().clone()),
            Err(_) if fold_public_error(Self::RELEASE) => Err(Error::ReleaseUnavailable.into()),
            Err(error) => Err(error),
        }
    }

    /// The declared mode decides here which fields and lines a node keeps.
    fn admit<N, E>(&self, id: EntityId, node: FoldNode<N, E>) -> Result<AdjacencyRow<N, E>, Error> {
        let mut kept = AdjacencyRow {
            row: fold_field(Self::RELEASE, node.readable).then_some(node.row),
            blocked: false,
            lines: BTreeMap::new(),
        };
        for line in node.lines {
            let standing = line.visible.is_some();
            if !fold_present(standing, line.target.table() == self.relation.to()) {
                return Err(MISSING);
            }
            let visible = line.visible.unwrap_or(false);
            let decision = fold_target(Self::WITHHELD, Self::RELEASE, visible, false, kept.blocked);
            kept.blocked = decision.blocked;
            if !decision.retain {
                continue;
            }
            let key = match (self.relation.identified(), line.id) {
                (Some(_), Some(key)) => key,
                (None, None) => line.target,
                _ => return Err(Error::Schema("relation fold line identity mismatch")),
            };
            let row = fold_field(Self::RELEASE, line.readable).then_some(line.row);
            if kept.lines.insert(key, (line.target, row)).is_some() {
                return Err(Error::Law {
                    law: GraphBreach::Uniqueness,
                    entity: id,
                });
            }
        }
        Ok(kept)
    }

    /// One reader invocation. The only observations handed to the memo
    /// resolver are the admitted projection and ordered child answers.
    pub fn read<Fault: From<Error>>(
        &self,
        view: &ReadView,
        work: &Work,
        fields: (&[SchemaAspectId], &[SchemaAspectId]),
        resolve: impl FnMut(
            EntityId,
            FoldEvidence<Vec<Value>, Vec<Value>, L::Summary>,
        ) -> Result<Arc<Reduced<L::Summary>>, Fault>,
    ) -> Result<Reduced<L::Summary>, Fault> {
        work.checkpoint().map_err(Error::from)?;
        if Self::RELEASE {
            return Err(Error::ReleaseUnavailable.into());
        }
        if !view.exists(self.root)? {
            return Ok(Reduced::Undisclosed);
        }
        let load = |id| {
            work.charge(
                1,
                ChargedBytes::new(usize_to_u64(
                    size_of::<AdjacencyRow<Vec<Value>, Vec<Value>>>(),
                )),
            )?;
            let row = projection(view, id, fields.0)?;
            let mut lines = Vec::new();
            view.rows().scan_while(
                &crate::rows::out_range(id, self.relation.kind()),
                |key, half| {
                    work.checkpoint()?;
                    let target = key.item();
                    let edge = crate::rows::named(half.cell());
                    // A private line omits its part just as a private target
                    // does, so both take the one declared decision. Neither
                    // is charged, or the ledger would count what is hidden.
                    let visible = match view.rows().placement(target)? {
                        None => None,
                        Some(_) => Some(
                            view.exists(target)?
                                && edge.map_or(Ok(true), |line| view.exists(line))?,
                        ),
                    };
                    let mut row = Some(Vec::new());
                    if visible == Some(true) {
                        work.charge(
                            1,
                            ChargedBytes::new(usize_to_u64(size_of::<
                                Operand<Vec<Value>, L::Summary>,
                            >())),
                        )?;
                        if let Some(line) = edge {
                            row = projection(view, line, fields.1)?;
                        }
                    }
                    lines.push(FoldLine {
                        id: edge,
                        target,
                        visible,
                        readable: row.is_some(),
                        row: row.unwrap_or_default(),
                    });
                    Ok(true)
                },
            )?;
            Ok(FoldNode {
                readable: row.is_some(),
                row: row.unwrap_or_default(),
                lines,
            })
        };
        self.settle(load, resolve)
    }

    /// A signal node already has settled children. Admit its operands
    /// exactly as discovery does, then enter the same local evaluator.
    pub fn released<N, E>(
        &self,
        node: FoldNode<N, (E, L::Summary)>,
        project_node: impl Fn(&N) -> Result<L::Node, Error>,
        project_edge: impl Fn(&E) -> Result<L::Edge, Error>,
    ) -> Result<L::Summary, Error> {
        if !Self::RELEASE {
            return Err(Error::ReleaseUnavailable);
        }
        let answer = || -> Result<_, Error> {
            let row = self.admit(self.root, node)?;
            let mut lines = Vec::with_capacity(row.lines.len());
            for (id, (target, payload)) in row.lines {
                let (line, value) = payload.ok_or(MISSING)?;
                lines.push(Operand {
                    id,
                    target,
                    line: Some(line),
                    child: Arc::new(Reduced::Complete(value)),
                });
            }
            let inputs = FoldEvidence {
                row: row.row,
                blocked: row.blocked,
                lines,
            };
            inputs.apply::<L>(project_node, project_edge)
        };
        match answer() {
            Ok(Reduced::Complete(answer)) => Ok(answer),
            _ => Err(Error::ReleaseUnavailable),
        }
    }
}

/// `None` when the reader may not observe one of `fields`. A field it may
/// observe always holds one value, so an empty one is a fault.
fn projection(
    view: &ReadView,
    id: EntityId,
    fields: &[SchemaAspectId],
) -> Result<Option<Vec<Value>>, Error> {
    let (_, cells) = view.fields(id, fields)?.ok_or(MISSING)?;
    cells
        .into_iter()
        .map(|cell| match cell {
            DisclosedOptional::Present(values) => match values.as_ref() {
                [value] => Ok(Some(value.clone())),
                _ => Err(MISSING),
            },
            DisclosedOptional::Withheld => Ok(None),
            DisclosedOptional::Absent => Err(MISSING),
        })
        .collect()
}

impl<S: WorthSummary> FoldEvidence<Vec<Value>, Vec<Value>, S> {
    /// The memo recipe binds every retained line, including its identity,
    /// and only the child's disclosed value. No hidden id enters the key.
    pub fn recipe(&self, id: EntityId) -> Result<[u8; 32], Error> {
        let mut hash = Derivation::new(Domain::Memo)
            .fixed(b"fold-v1")
            .fixed(&id.to_le_bytes())
            .fixed(&[u8::from(self.blocked)])
            .framed(encode_column(&self.row)?.as_bytes());
        for op in &self.lines {
            hash = hash
                .fixed(&op.id.to_le_bytes())
                .fixed(&op.target.to_le_bytes())
                .framed(encode_column(&op.line)?.as_bytes())
                .framed(encode_column(op.child.as_ref())?.as_bytes());
        }
        Ok(hash.finish())
    }
}

impl<N, E, S: WorthSummary> FoldEvidence<N, E, S> {
    /// Evaluate one node. Readers and releases share this evaluator.
    pub fn apply<L: FoldDisclosure<Summary = S>>(
        &self,
        node: impl Fn(&N) -> Result<L::Node, Error>,
        edge: impl Fn(&E) -> Result<L::Edge, Error>,
    ) -> Result<Reduced<S>, Error> {
        if !fold_apply(
            self.row.is_some() && !self.blocked,
            self.lines.iter().all(|op| op.line.is_some()),
            (self.lines.iter()).all(|op| matches!(*op.child, Reduced::Complete(_))),
        ) {
            return Ok(Reduced::Undisclosed);
        }
        let mut value = L::node(node(self.row.as_ref().ok_or(MISSING)?)?);
        for operand in &self.lines {
            let Reduced::Complete(child) = operand.child.as_ref() else {
                return Err(MISSING);
            };
            let lifted = L::edge(edge(operand.line.as_ref().ok_or(MISSING)?)?, child);
            value = value.combine(&lifted);
        }
        // A dishonest bound or out-of-band state must not widen a release.
        // Only the decoded, canonical payload crosses it. The release doors
        // replace every refusal here with one that names nothing.
        let release = RelationFold::<L>::RELEASE;
        let bytes = encode_column(&value)?;
        if !fold_payload(release, bytes.as_bytes().len(), S::MAX_WIRE_BYTES) {
            return Err(Error::Schema(
                "fold summary exceeds its declared wire bound",
            ));
        }
        if release {
            value = bytes.decode()?;
        }
        Ok(Reduced::Complete(value))
    }
}

impl DerivedDecl {
    /// Each child is the same installed output at the target. Signal owns
    /// blocked reads, retries and equality cutoff.
    pub fn released_fold<L: FoldDisclosure>(
        output: SchemaAspectId,
        kind: u32,
        node: Vec<SchemaAspectId>,
        edge: Vec<SchemaAspectId>,
        apply: impl Fn(
                &RelationFold<'_, L>,
                FoldNode<Vec<Value>, (Vec<Value>, Value)>,
            ) -> Result<Value, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self::folded(
            output,
            kind,
            (node, edge),
            move |relation, subject, node| {
                let fold = RelationFold::<L>::new(relation, subject)
                    .map_err(|_| Unproduced::refused("release unavailable"))?;
                apply(&fold, node)
            },
        )
    }
}
