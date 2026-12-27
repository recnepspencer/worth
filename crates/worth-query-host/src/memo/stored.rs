//! Durable memo rows bind a recipe, audience, footprint and producing
//! commit to a typed output and its observations. Maintenance can check
//! the declaration without reading a spilled output.

mod inputs;

pub(crate) use inputs::{subject, Input};

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{
    usize_to_u64, BranchId, CommitId, Derivation, Domain, EntityId, SchemaAspectId, ScopeKey,
};
use worth_query_decl::{ProducerDecl, ProgramDecl};
use worth_relational::{
    reads_installed, DecodedRead, MemoStanding, ReadSession, ReadSource, RecipeStamp,
    RecordedReads, StoredCell, StoredReads as Fields,
};
use worth_value::{InlineBytes, Value};

use super::{Cached, Demands, Witness};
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
    pub(crate) output: Option<inputs::Coordinate>,
}

impl Demand {
    /// What `held` demands cost a resident answer, in units of 64 bytes.
    pub(crate) const fn units(held: usize) -> usize {
        held.saturating_mul(2)
    }
}

// Page observations now carry reverse routes. Older generations are cache misses.
const LAYOUT: u64 = 3;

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
    program: &ProgramDecl,
    decl: ProducerDecl,
    (binding, branch): (MemoBinding, BranchId),
    (at, cached): (CommitId, &Cached),
    subject: Option<([u8; 32], inputs::Coordinate)>,
) -> Result<Vec<Value>, Error> {
    use Value::{Bytes, Text, UInt};
    // The header already binds the root stamp. Only descendants need
    // independent stamps, including those which recorded no observations.
    // One of the root's own producer has none but the root's, repeated here:
    // a row without stamps is a leaf's.
    let children = cached
        .reads
        .recipes()
        .iter()
        .filter(|r| cached.demands.any() || r.name != decl.name());
    let mut row = vec![
        Bytes(InlineBytes::from_array(&binding.0)),
        UInt(branch.get()),
        Bytes(InlineBytes::from_array(&at.to_bytes())),
        Bytes(InlineBytes::from_array(&generation(program, decl))),
        (*cached.value).clone(),
        inputs::pack(&cached.inputs)?,
    ];
    if let Some((audience, (id, index))) = subject {
        row.extend([
            Bytes(InlineBytes::from_array(&audience)),
            Value::Entity(id),
            UInt(usize_to_u64(index)),
        ]);
    }
    for r in children {
        row.extend([
            UInt(r.version.into()),
            Text(r.name.into()),
            Text(r.output.0.into()),
            UInt(r.output.1.into()),
            UInt(r.schema),
        ]);
    }
    // The leading value type delimits each section. The common case of
    // one whole row needs only its entity after the output.
    let mask = cached.reads.coarsening();
    if mask != 0 {
        row.push(Value::Int(mask.into()));
    }
    for w in cached.witnesses.iter() {
        row.extend([
            Text("witness".into()),
            Value::Entity(w.entity),
            UInt(w.scope.get()),
            UInt(w.needed.0),
            UInt(usize_to_u64(w.needed.1.len())),
        ]);
        row.extend(w.needed.1.iter().copied().map(UInt));
    }
    for read in cached.reads.reads() {
        read.encode(&mut row)?;
    }
    Ok(row)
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
    (expected, root): ([u8; 32], RecipeStamp),
) -> Result<Option<Cached>, Error> {
    let Some(row) = home.memo(slot.0, slot.1, |cell| digest(cell, 3) == Some(expected))? else {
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
        identity: Default::default(),
        from,
        value: Arc::new(value.clone()),
        reads: Arc::new(meta.reads),
        witnesses: Arc::new(meta.witnesses),
        inputs: Arc::new(meta.inputs),
        demand,
        demands: Demands::unnamed_if(meta.demanded),
        outside: Default::default(),
        publication: None,
    }))
}

pub(crate) struct Metadata {
    pub(crate) reads: RecordedReads,
    pub(crate) witnesses: BTreeSet<Witness>,
    pub(crate) inputs: BTreeSet<Input>,
    /// Whether it demanded others, which were saved with it.
    pub(crate) demanded: bool,
}

/// Inspection needs the same observations as reuse, without loading the result.
pub(crate) fn metadata(
    program: &ProgramDecl,
    tail: &[Value],
    root: Option<RecipeStamp>,
) -> Result<Option<Metadata>, Error> {
    let Some(Value::Bytes(bytes)) = tail.first() else {
        return Err(corrupt());
    };
    let (inputs, mut units) = inputs::unpack(bytes.as_bytes()).ok_or_else(corrupt)?;
    let mut session = ReadSession::default();
    if let Some(root) = root {
        session.recipe(root);
    }
    let mut demanded = false;
    let keep = |r| {
        demanded = true;
        session.recipe(r);
    };
    let Some(start) = recipes(program, |i| tail.get(i), keep)? else {
        return Ok(None);
    };
    let fields = tail.get(start..).ok_or_else(corrupt)?;
    let (mask, fields) = match fields {
        [Value::Int(mask), rest @ ..] => (u8::try_from(*mask).map_err(|_| corrupt())?, rest),
        _ => (0, fields),
    };
    let mut fields = Fields::new(fields);
    let mut witnesses = BTreeSet::new();
    while fields.tagged("witness") {
        let witness = witness(&mut fields).ok_or_else(corrupt)?;
        units += witness.units();
        if units > 65_536 {
            return Err(corrupt());
        }
        witnesses.insert(witness);
    }

    let names = |source, name: &str| declared(program, source, name);
    // Charge encoded observations before streaming union can deduplicate or coarsen them.
    while !fields.is_empty() {
        let DecodedRead::Installed(read) = fields.read(&names).ok_or_else(corrupt)? else {
            return Ok(None);
        };
        units += read.units();
        if units > 65_536 {
            return Err(corrupt());
        }
        session.observe(read);
    }
    Ok(Some(Metadata {
        inputs,
        demanded,
        witnesses,
        reads: session.finish().with_coarsening(mask).ok_or_else(corrupt)?,
    }))
}

fn witness(fields: &mut Fields<'_>) -> Option<Witness> {
    let entity = fields.entity()?;
    let scope = ScopeKey::__from_raw_storage(fields.uint()?);
    let builtin = fields.uint()?;
    let domain = (0..fields.len()?)
        .map(|_| fields.uint())
        .collect::<Option<_>>()?;
    Some(Witness {
        entity,
        scope,
        needed: (builtin, domain),
    })
}

/// Stamps precede variable-length operands so retirement never opens a blob.
fn recipes<'a>(
    program: &ProgramDecl,
    field: impl Fn(usize) -> Option<&'a Value>,
    mut keep: impl FnMut(RecipeStamp),
) -> Result<Option<usize>, Error> {
    // The first tail slot holds packed inputs. Only a published coordinate
    // starts with an audience digest. Its three fields are always inline.
    let mut at = match field(1) {
        Some(Value::Bytes(audience)) => {
            if audience.as_bytes().len() != 32
                || !matches!(
                    (field(2), field(3)),
                    (Some(Value::Entity(_)), Some(Value::UInt(_)))
                )
            {
                return Err(corrupt());
            }
            4
        }
        _ => 1,
    };
    while let Some(Value::UInt(version)) = field(at) {
        let (
            Some(Value::Text(name)),
            Some(Value::Text(output)),
            Some(Value::UInt(revision)),
            Some(Value::UInt(schema)),
        ) = (field(at + 1), field(at + 2), field(at + 3), field(at + 4))
        else {
            return Err(corrupt());
        };
        let Some(r) = producer(program, name).map(stamp) else {
            return Ok(None);
        };
        if (
            u64::from(r.version),
            r.output.0,
            u64::from(r.output.1),
            r.schema,
        ) != (*version, output.as_ref(), *revision, *schema)
        {
            return Ok(None);
        }
        keep(r);
        at += 5;
    }
    Ok(Some(at))
}

fn digest(row: &StoredCell, at: usize) -> Option<[u8; 32]> {
    let Value::Bytes(bytes) = row.field(at)? else {
        return None;
    };
    bytes.as_bytes().try_into().ok()
}

/// The identity every durable row of `decl` under `program` carries. It
/// also binds the layout, independently of the slot identity.
pub(crate) fn generation(program: &ProgramDecl, decl: ProducerDecl) -> [u8; 32] {
    let output = decl.output();
    Derivation::new(Domain::Memo)
        .u64(LAYOUT)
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
pub(crate) fn standing_under(program: &ProgramDecl) -> impl Fn(&StoredCell) -> MemoStanding + '_ {
    let generations: BTreeSet<_> = (program.parts().producers.iter())
        .map(|decl| generation(program, *decl))
        .collect();
    move |row| {
        if !digest(row, 3).is_some_and(|g| generations.contains(&g)) {
            return MemoStanding::Superseded;
        }
        let (Some(Value::UInt(branch)), Some(at), Ok(Some(start))) = (
            row.field(1),
            digest(row, 2),
            recipes(program, |i| row.field(5 + i), |_| {}),
        ) else {
            return MemoStanding::Superseded;
        };
        if !reads_installed(row, 5 + start, &|source, name| {
            declared(program, source, name)
        }) {
            return MemoStanding::Superseded;
        }
        MemoStanding::Computed {
            branch: BranchId::new(*branch),
            at: CommitId::from_bytes(at),
        }
    }
}

/// The producer `program` declares as `name`.
pub(crate) fn producer(program: &ProgramDecl, name: &str) -> Option<ProducerDecl> {
    let mut producers = program.parts().producers.iter();
    producers.find(|p| p.name() == name).copied()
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
