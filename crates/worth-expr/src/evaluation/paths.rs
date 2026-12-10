//! Consumed-path recording.
//!
//! Every held value knows where it came from: an operand path, a constructor
//! over parts with their own origins, or a computation whose reads are
//! already recorded. Field access, binders, and lazy selection pass origins
//! through without reading; an operation records a read only when its result
//! depends on what it inspected. Reads merge per path to the strongest kind.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::error::ExpressionResult;
use crate::types::ExpressionType;
use crate::width::u32_to_usize;

use super::invariant::Established;
use super::meter::EvaluationMeter;
use super::value::{key_order, ExpressionValue};

mod reads;

pub use reads::{ExpressionConsumption, ExpressionPathStep, ExpressionRead, ExpressionReadKind};

pub(super) type PathId = u32;

/// Bytes retained per recorded path node, before any map key it names.
const PATH_NODE_BYTES: u64 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Operand(u32),
    Field(u32),
    Element(u64),
    Key(ExpressionValue),
}

impl Ord for Step {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Operand(a), Self::Operand(b)) | (Self::Field(a), Self::Field(b)) => a.cmp(b),
            (Self::Element(a), Self::Element(b)) => a.cmp(b),
            (Self::Key(a), Self::Key(b)) => key_order(a, b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

impl PartialOrd for Step {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Step {
    fn rank(&self) -> u8 {
        match self {
            Self::Operand(_) => 0,
            Self::Field(_) => 1,
            Self::Element(_) => 2,
            Self::Key(_) => 3,
        }
    }
}

/// Where a held value came from.
#[derive(Debug, Clone)]
pub(super) enum Origin {
    /// Computed from values whose reads are already recorded.
    Computed,
    Path(PathId),
    /// A constructor's parts, in the value's item order: list and record
    /// literals, `some`, comprehension results, and map entries.
    Parts(Arc<Parts>),
}

impl Origin {
    pub(super) fn path(&self) -> Option<PathId> {
        match self {
            Self::Path(path) => Some(*path),
            Self::Computed | Self::Parts(_) => None,
        }
    }
}

/// One constructed value's part origins, named by the id its recorder gave
/// it at construction. Clones of the value share the id, so consuming any
/// of them consumes the parts once.
#[derive(Debug)]
pub(super) struct Parts {
    id: u64,
    origins: Box<[Origin]>,
}

impl Parts {
    /// The origin of item `index`; a parts list holds one per item.
    pub(super) fn part(&self, index: usize) -> ExpressionResult<Origin> {
        self.origins
            .get(index)
            .cloned()
            .established("a parts list holds one origin per item")
    }
}

#[derive(Default)]
pub(super) struct Recorder {
    nodes: Vec<(Option<PathId>, Step)>,
    index: BTreeMap<(Option<PathId>, Step), PathId>,
    kinds: Vec<Option<ExpressionReadKind>>,
    /// The id the next constructed parts list receives.
    next_parts: u64,
    /// Ids of the parts lists already consumed.
    consumed: BTreeSet<u64>,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Recorder")
            .field("paths", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

impl Recorder {
    fn intern(
        &mut self,
        parent: Option<PathId>,
        step: Step,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<PathId> {
        let key = (parent, step);
        if let Some(path) = self.index.get(&key) {
            return Ok(*path);
        }
        let named = match &key.1 {
            Step::Key(value) => value.logical_bytes(),
            Step::Operand(_) | Step::Field(_) | Step::Element(_) => 0,
        };
        meter.retain(PATH_NODE_BYTES.saturating_add(named))?;
        // Each node retains 16 charged bytes, so the retained-bytes ceiling
        // bounds the path count far below `u32::MAX`.
        let path = PathId::try_from(self.nodes.len())
            .ok()
            .established("recorded paths fit a u32 id")?;
        self.nodes.push(key.clone());
        self.kinds.push(None);
        self.index.insert(key, path);
        Ok(path)
    }

    pub(super) fn operand(
        &mut self,
        slot: u32,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<PathId> {
        self.intern(None, Step::Operand(slot), meter)
    }

    pub(super) fn field(
        &mut self,
        parent: PathId,
        index: u32,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<PathId> {
        self.intern(Some(parent), Step::Field(index), meter)
    }

    pub(super) fn element(
        &mut self,
        parent: PathId,
        index: u64,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<PathId> {
        self.intern(Some(parent), Step::Element(index), meter)
    }

    /// The path of `key`'s entry. Hashing the key is linear in its bytes, so
    /// callers pay for it before interning.
    pub(super) fn key(
        &mut self,
        parent: PathId,
        key: ExpressionValue,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<PathId> {
        self.intern(Some(parent), Step::Key(key), meter)
    }

    /// The origin of a constructed value; parts that are all computed need
    /// no tracking.
    pub(super) fn parts(&mut self, origins: Vec<Origin>) -> ExpressionResult<Origin> {
        if origins
            .iter()
            .all(|origin| matches!(origin, Origin::Computed))
        {
            return Ok(Origin::Computed);
        }
        let id = self.next_parts;
        // Every construction is a charged step, so the work ceiling bounds
        // the count below `u64::MAX`.
        self.next_parts = id
            .checked_add(1)
            .established("parts ids stay below u64::MAX")?;
        Ok(Origin::Parts(Arc::new(Parts {
            id,
            origins: origins.into_boxed_slice(),
        })))
    }

    /// Records a read of `kind` at `path`, charging the input it inspected.
    pub(super) fn read(
        &mut self,
        path: PathId,
        kind: ExpressionReadKind,
        value: &ExpressionValue,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<()> {
        let slot = self
            .kinds
            .get_mut(u32_to_usize(path))
            .established("read paths are interned")?;
        if *slot >= Some(kind) {
            return Ok(());
        }
        let bytes = match kind {
            ExpressionReadKind::Value => value.logical_bytes(),
            ExpressionReadKind::Presence
            | ExpressionReadKind::Prefix(_)
            | ExpressionReadKind::Length => 8,
        };
        meter.input(bytes)?;
        *slot = Some(kind);
        Ok(())
    }

    /// Records a read of `kind` when `origin` is an operand path.
    pub(super) fn read_origin(
        &mut self,
        origin: &Origin,
        kind: ExpressionReadKind,
        value: &ExpressionValue,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<()> {
        match origin.path() {
            Some(path) => self.read(path, kind, value, meter),
            None => Ok(()),
        }
    }

    /// Records that the whole of `value` was used. Each parts list is
    /// consumed once, so repeated uses of one constructed value cost nothing
    /// further.
    pub(super) fn consume(
        &mut self,
        value: &ExpressionValue,
        origin: &Origin,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<()> {
        let mut pending = vec![(value.clone(), origin.clone())];
        while let Some((value, origin)) = pending.pop() {
            match origin {
                Origin::Computed => {}
                Origin::Path(path) => self.read(path, ExpressionReadKind::Value, &value, meter)?,
                Origin::Parts(parts) => {
                    if !self.consumed.insert(parts.id) {
                        continue;
                    }
                    meter.retain(8)?;
                    // A present option's one part, or a composite's items.
                    let inner = value.as_option().flatten();
                    let items = inner.into_iter().chain(value.items().unwrap_or_default());
                    for (item, part) in items.zip(parts.origins.iter()) {
                        pending.push((item.clone(), part.clone()));
                    }
                }
            }
        }
        Ok(())
    }

    /// The recorded reads, named by `slots` and sorted.
    pub(super) fn finish(
        &self,
        slots: &[(Box<str>, ExpressionType)],
    ) -> ExpressionResult<ExpressionConsumption> {
        let mut reads = Vec::new();
        for (kind, path) in self.kinds.iter().zip(0..) {
            if let Some(kind) = *kind {
                reads.push(self.named_read(path, kind, slots)?);
            }
        }
        reads.sort();
        Ok(ExpressionConsumption {
            reads: reads.into_boxed_slice(),
        })
    }

    /// The read of `kind` at `path`, its steps walked up to the operand.
    fn named_read(
        &self,
        path: PathId,
        kind: ExpressionReadKind,
        slots: &[(Box<str>, ExpressionType)],
    ) -> ExpressionResult<ExpressionRead> {
        let mut steps = Vec::new();
        let mut at = Some(path);
        let mut operand = 0;
        while let Some(node) = at {
            let (parent, step) = self
                .nodes
                .get(u32_to_usize(node))
                .established("path parents are interned before their children")?;
            match step {
                Step::Operand(slot) => operand = *slot,
                Step::Field(index) => steps.push(ExpressionPathStep::Field(*index)),
                Step::Element(index) => steps.push(ExpressionPathStep::Element(*index)),
                Step::Key(key) => steps.push(ExpressionPathStep::Key(key.clone())),
            }
            at = *parent;
        }
        steps.reverse();
        let (name, _) = slots
            .get(u32_to_usize(operand))
            .established("operand paths name compiled slots")?;
        Ok(ExpressionRead {
            operand: name.clone(),
            path: steps.into_boxed_slice(),
            kind,
        })
    }
}
