//! Durable memo rows bind a recipe, audience, footprint and producing
//! commit to a typed output and its observations. Maintenance can check
//! the declaration without reading a spilled output.

pub(crate) use worth_relational::MemoInput as Input;

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, Derivation, Domain, EntityId, SchemaAspectId};
use worth_query_decl::{ProducerDecl, ProgramDecl};
use worth_relational::{MemoStanding, ReadSource, RecipeStamp, StoredCell};
use worth_value::Value;

use super::{Cached, Demands};
use crate::Error;

/// A slot binds recipe, program, posture and footprint. Nonempty direct
/// footprints also bind the relation epoch. Slots are claimed in this order.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct MemoBinding([u8; 32]);

impl MemoBinding {
    pub(crate) const fn new(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    pub(crate) const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// A reading as one that demanded it knows it: enough to find its answer
/// again, and the slot that answer is saved in.
// v2-guard: plain-data
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Demand {
    pub(crate) identity: [u8; 32],
    pub(crate) binding: MemoBinding,
    pub(crate) producer: &'static str,
    pub(crate) output: Option<(EntityId, usize)>,
}

/// Paired durable keys only. The rows themselves remain subject to retirement.
pub(crate) struct GestureSlots {
    pub(crate) parent: BranchId,
    pub(crate) offers: std::collections::BTreeMap<MemoBinding, GestureOffer>,
}

pub(crate) struct GestureOffer {
    pub(crate) reader: worth_relational::Reader,
    pub(crate) source: [u8; 32],
    pub(crate) parent: [u8; 32],
    pub(crate) epoch: CommitId,
    pub(crate) demand: Demand,
    pub(crate) target: MemoBinding,
    pub(crate) children: Demands,
    pub(crate) at: CommitId,
    pub(crate) units: usize,
    pub(crate) bytes: usize,
}

impl GestureOffer {
    /// A replacement must not borrow a reservation for a smaller spill.
    fn matches(&self, cell: &StoredCell) -> bool {
        let bytes = match cell.field(4) {
            Some(Value::Bytes(value)) => Some(value.as_bytes().len()),
            _ => cell
                .slot(4)
                .and_then(|slot| usize::try_from(slot.spill()?.blob().length()).ok()),
        };
        bytes == Some(self.bytes)
            && matches!(cell.field(2), Some(Value::Bytes(at)) if at.as_bytes() == self.at.to_bytes())
    }
}

impl Demand {
    /// What `held` demands cost a resident answer, in units of 64 bytes.
    pub(crate) const fn units(held: usize) -> usize {
        held.saturating_mul(2)
    }
}

// Ordered child questions and the direct subset of disclosure obligations.
const LAYOUT: u64 = 7;

pub(crate) fn stamp(decl: ProducerDecl) -> RecipeStamp {
    let output = decl.output();
    RecipeStamp {
        name: decl.name(),
        version: decl.version().into(),
        output: (output.namespace(), output.version().into()),
        schema: output.schema_digest(),
    }
}

pub(crate) fn encode(
    (program, page_size): (&ProgramDecl, NonZeroU32),
    decl: ProducerDecl,
    (binding, branch): (MemoBinding, BranchId),
    (at, cached): (CommitId, &Cached),
    subject: Option<([u8; 32], (EntityId, usize))>,
) -> Result<Vec<Value>, Error> {
    Ok(worth_relational::memo_row(
        (binding.as_bytes(), branch, at),
        (generation(program, decl, page_size), decl.name()),
        &cached.value,
        (
            &cached.inputs,
            &cached.witnesses,
            &cached.deadline_rows,
            cached.direct.as_deref(),
        ),
        (&cached.reads, cached.demands.any()),
        subject,
    )?)
}

fn corrupt() -> Error {
    worth_relational::Error::Corrupt("memo dependencies").into()
}

/// Check the inline generation before Home materializes even one spilled field.
pub(crate) fn decode(
    home: &worth_home::Home,
    slot: (EntityId, SchemaAspectId),
    program: &ProgramDecl,
    demand: Demand,
    offer: Option<&GestureOffer>,
    (expected, root): ([u8; 32], RecipeStamp),
) -> Result<Option<Cached>, Error> {
    let Some(row) = home.memo(slot.0, slot.1, |cell| {
        matches!(cell.field(3), Some(Value::Bytes(bytes)) if bytes.as_bytes() == expected)
            && offer.is_none_or(|offer| offer.matches(cell))
    })?
    else {
        return Ok(None);
    };
    let [Value::Bytes(bound), Value::UInt(_), Value::Bytes(at), _, value, ..] = row.as_slice()
    else {
        return Err(corrupt());
    };
    if bound.as_bytes() != demand.binding.as_bytes() {
        return Ok(None);
    }
    let from = CommitId::from_bytes(at.as_bytes().try_into().map_err(|_| corrupt())?);
    let Some(meta) = metadata(program, row.get(5..).ok_or_else(corrupt)?, Some(root))? else {
        return Ok(None);
    };
    Ok(Some(Cached {
        direct: meta
            .reads
            .reads()
            .iter()
            .any(|r| matches!(r, worth_relational::RecordedRead::Asked { .. }))
            .then(|| Arc::new(meta.direct)),
        identity: Default::default(),
        from,
        value: Arc::new(value.clone()),
        reads: Arc::new(meta.reads),
        witnesses: Arc::new(meta.witnesses),
        deadline_rows: Arc::new(meta.deadline_rows),
        inputs: Arc::new(meta.inputs),
        demand,
        demands: Demands::unnamed_if(meta.demanded),
        outside: Default::default(),
        publication: None,
    }))
}

pub(crate) fn metadata(
    program: &ProgramDecl,
    tail: &[Value],
    root: Option<RecipeStamp>,
) -> Result<Option<worth_relational::MemoMetadata>, Error> {
    Ok(worth_relational::memo_metadata(
        &|n| producer(program, n).map(stamp),
        &|s, n| declared(program, s, n),
        tail,
        root,
    )?)
}

/// The identity every durable row of `decl` under `program` carries. It
/// also binds the layout, independently of the slot identity.
pub(crate) fn generation(
    program: &ProgramDecl,
    decl: ProducerDecl,
    page_size: NonZeroU32,
) -> [u8; 32] {
    let output = decl.output();
    Derivation::new(Domain::Memo)
        .u64(LAYOUT)
        // A producer or any child may have returned an implicit query page.
        .u64(u64::from(page_size.get()))
        .framed(program.name().as_bytes())
        .u64(u64::from(program.version()))
        .framed(decl.name().as_bytes())
        .u64(u64::from(decl.version()))
        .framed(output.namespace().as_bytes())
        .u64(u64::from(output.version()))
        .u64(output.schema_digest())
        .finish()
}

/// How durable rows stand under `program`.
pub(crate) fn standing_under(
    program: &ProgramDecl,
    page_size: NonZeroU32,
) -> impl Fn(&StoredCell) -> MemoStanding + '_ {
    let generations: BTreeSet<_> = recipes(program)
        .map(|decl| generation(program, decl, page_size))
        .collect();
    move |row| {
        worth_relational::memo_standing(
            row,
            &generations,
            &|n| producer(program, n).map(stamp),
            &|s, n| declared(program, s, n),
        )
    }
}

/// The producer `program` declares as `name`.
pub(crate) fn producer(program: &ProgramDecl, name: &str) -> Option<ProducerDecl> {
    recipes(program).find(|p| p.name() == name)
}

fn recipes(program: &ProgramDecl) -> impl Iterator<Item = ProducerDecl> + '_ {
    let parts = program.parts();
    parts.producers.iter().copied().chain(
        parts
            .folds
            .iter()
            .filter(|f| !matches!(f.mode(), worth_query_decl::FoldMode::Releases { .. }))
            .map(|f| f.producer()),
    )
}

/// The declaration of `program` an observation of `source` names.
fn declared(p: &ProgramDecl, source: ReadSource, name: &str) -> Option<&'static str> {
    let parts = p.parts();
    match source {
        ReadSource::Output => Some(producer(p, name)?.name()),
        ReadSource::Index | ReadSource::Area => {
            Some(p.indexes().iter().find(|i| i.name() == name)?.name())
        }
        ReadSource::Query => Some(parts.queries.iter().find(|q| q.name() == name)?.name()),
        ReadSource::Pairs => Some(
            parts
                .pair_producers
                .iter()
                .find(|r| r.name() == name)?
                .name(),
        ),
        ReadSource::Coverage => parts
            .path_producers
            .iter()
            .map(|r| r.name())
            .chain(parts.pair_producers.iter().map(|r| r.name()))
            .find(|n| *n == name),
    }
}
