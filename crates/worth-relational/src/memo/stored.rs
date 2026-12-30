//! The durable memo layout is shared by validation, retirement and posting maintenance.
use super::MemoStanding;
use crate::readings::{reads_installed, DecodedRead, StoredReads as Fields};
use crate::rows::{memo_inputs as inputs, MemoInput};
use crate::{Error, ReadSession, ReadSource, RecipeStamp, RecordedReads, StoredCell};
use std::collections::BTreeSet;
use worth_id::{usize_to_u64, BranchId, CommitId, EntityId, ScopeKey};
use worth_value::{InlineBytes, Value};

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
// v2-guard: plain-data
pub struct MemoWitness {
    pub entity: worth_id::EntityId,
    pub scope: worth_id::ScopeKey,
    pub needed: (u64, Vec<u64>),
}
impl MemoWitness {
    pub fn units(&self) -> usize {
        (40 + 8 * self.needed.1.len()).div_ceil(64)
    }
}

pub fn memo_row(
    (binding, branch, at): (&[u8; 32], BranchId, CommitId),
    (generation, name): ([u8; 32], &str),
    value: &Value,
    (inputs, witnesses, deadline_rows): (
        &BTreeSet<MemoInput>,
        &BTreeSet<MemoWitness>,
        &BTreeSet<EntityId>,
    ),
    (reads, demanded): (&RecordedReads, bool),
    subject: Option<([u8; 32], (EntityId, usize))>,
) -> Result<Vec<Value>, Error> {
    let units = reads.units()
        + deadline_rows.len()
        + MemoInput::units(inputs.len())
        + witnesses.iter().map(MemoWitness::units).sum::<usize>();
    if units > crate::MAX_READING_UNITS {
        return Err(corrupt());
    }
    use Value::{Bytes, UInt};
    let mut row = vec![
        Bytes(InlineBytes::from_array(binding)),
        UInt(branch.get()),
        Bytes(InlineBytes::from_array(&at.to_bytes())),
        Bytes(InlineBytes::from_array(&generation)),
        value.clone(),
    ];
    inputs::pack(inputs, &mut row)?;
    if let Some((audience, (id, index))) = subject {
        row.extend([
            Bytes(InlineBytes::from_array(&audience)),
            Value::Entity(id),
            UInt(usize_to_u64(index)),
        ]);
    }
    // A leaf memo already binds the root recipe in its header.
    observations(
        &mut row,
        reads,
        (!demanded).then_some(name),
        witnesses,
        deadline_rows,
    )?;
    Ok(row)
}

impl RecordedReads {
    /// Same tagged observations as a durable memo, including the root
    /// recipe. An answer has no evictable memo header or causal slot list.
    pub fn evidence(&self, witnesses: &BTreeSet<MemoWitness>) -> Result<Vec<Value>, Error> {
        if self.units() + witnesses.iter().map(MemoWitness::units).sum::<usize>()
            > crate::MAX_READING_UNITS
        {
            return Err(corrupt());
        }
        let mut row = Vec::new();
        inputs::pack(&BTreeSet::new(), &mut row)?;
        observations(&mut row, self, None, witnesses, &BTreeSet::new())?;
        Ok(row)
    }
}

fn observations(
    row: &mut Vec<Value>,
    reads: &RecordedReads,
    root: Option<&str>,
    witnesses: &BTreeSet<MemoWitness>,
    deadline_rows: &BTreeSet<EntityId>,
) -> Result<(), Error> {
    use Value::{Text, UInt};
    for r in reads.recipes().iter().filter(|r| Some(r.name) != root) {
        row.extend([
            UInt(r.version.into()),
            Text(r.name.into()),
            Text(r.output.0.into()),
            UInt(r.output.1.into()),
            UInt(r.schema),
        ]);
    }
    // Each observation after the optional mask and witnesses has its own tag.
    let mask = reads.coarsening();
    if mask != 0 {
        row.push(Value::Int(mask.into()));
    }
    for w in witnesses {
        row.extend([
            Text("witness".into()),
            Value::Entity(w.entity),
            UInt(w.scope.get()),
            UInt(w.needed.0),
            UInt(usize_to_u64(w.needed.1.len())),
        ]);
        row.extend(w.needed.1.iter().copied().map(UInt));
    }
    for &id in deadline_rows {
        row.extend([Text("deadline".into()), Value::Entity(id)]);
    }
    for read in reads.reads() {
        read.encode(row)?;
    }
    Ok(())
}

fn corrupt() -> Error {
    Error::Corrupt("memo dependencies")
}

// v2-guard: plain-data
pub struct MemoMetadata {
    pub reads: RecordedReads,
    pub witnesses: BTreeSet<MemoWitness>,
    pub deadline_rows: BTreeSet<EntityId>,
    pub inputs: BTreeSet<MemoInput>,
    /// Whether it demanded others, which were saved with it.
    pub demanded: bool,
}

/// Inspection needs the same observations as reuse, without loading the result.
pub fn memo_metadata(
    lookup: &dyn Fn(&str) -> Option<RecipeStamp>,
    names: &dyn Fn(ReadSource, &str) -> Option<&'static str>,
    tail: &[Value],
    root: Option<RecipeStamp>,
) -> Result<Option<MemoMetadata>, Error> {
    let (inputs, offset) = inputs::unpack(|i| tail.get(i)).ok_or_else(corrupt)?;
    let mut units = MemoInput::units(inputs.len());
    let mut session = ReadSession::default();
    if let Some(root) = root {
        session.recipe(root);
    }
    let mut demanded = false;
    let keep = |r| {
        demanded = true;
        session.recipe(r);
    };
    let Some(start) = recipes(lookup, |i| tail.get(i), offset, keep)? else {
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
        if units > crate::MAX_READING_UNITS {
            return Err(corrupt());
        }
        witnesses.insert(witness);
    }

    let mut deadline_rows = BTreeSet::new();
    while fields.tagged("deadline") {
        units += 1;
        if units > crate::MAX_READING_UNITS
            || !deadline_rows.insert(fields.entity().ok_or_else(corrupt)?)
        {
            return Err(corrupt());
        }
    }
    // Charge encoded observations before streaming union can deduplicate or coarsen them.
    while !fields.is_empty() {
        let DecodedRead::Installed(read) = fields.read(names).ok_or_else(corrupt)? else {
            return Ok(None);
        };
        units += read.units();
        if units > crate::MAX_READING_UNITS {
            return Err(corrupt());
        }
        session.observe(read);
    }
    Ok(Some(MemoMetadata {
        inputs,
        demanded,
        witnesses,
        deadline_rows,
        reads: session.finish().with_coarsening(mask).ok_or_else(corrupt)?,
    }))
}

fn witness(fields: &mut Fields<'_>) -> Option<MemoWitness> {
    let entity = fields.entity()?;
    let scope = ScopeKey::__from_raw_storage(fields.uint()?);
    let builtin = fields.uint()?;
    let domain = (0..fields.len()?)
        .map(|_| fields.uint())
        .collect::<Option<_>>()?;
    Some(MemoWitness {
        entity,
        scope,
        needed: (builtin, domain),
    })
}

/// Stamps precede variable-length operands so retirement never opens a blob.
fn recipes<'a>(
    lookup: &dyn Fn(&str) -> Option<RecipeStamp>,
    field: impl Fn(usize) -> Option<&'a Value>,
    offset: usize,
    mut keep: impl FnMut(RecipeStamp),
) -> Result<Option<usize>, Error> {
    // Only a published coordinate
    // starts with an audience digest. Its three fields are always inline.
    let mut at = match field(offset) {
        Some(Value::Bytes(audience)) => {
            if audience.as_bytes().len() != 32
                || !matches!(
                    (field(offset + 1), field(offset + 2)),
                    (Some(Value::Entity(_)), Some(Value::UInt(_)))
                )
            {
                return Err(corrupt());
            }
            offset + 3
        }
        _ => offset,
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
        let Some(r) = lookup(name) else {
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

pub(super) fn digest(row: &StoredCell, at: usize) -> Option<[u8; 32]> {
    let Value::Bytes(bytes) = row.field(at)? else {
        return None;
    };
    bytes.as_bytes().try_into().ok()
}

pub fn memo_standing(
    row: &StoredCell,
    generations: &BTreeSet<[u8; 32]>,
    lookup: &dyn Fn(&str) -> Option<RecipeStamp>,
    names: &dyn Fn(ReadSource, &str) -> Option<&'static str>,
) -> MemoStanding {
    if !digest(row, 3).is_some_and(|g| generations.contains(&g)) {
        return MemoStanding::Superseded;
    }
    let (Some(Value::UInt(branch)), Some(at), Some(start)) = (
        row.field(1),
        digest(row, 2),
        inputs::offset(row).and_then(|start| {
            recipes(lookup, |i| row.field(5 + i), start, |_| {})
                .ok()
                .flatten()
        }),
    ) else {
        return MemoStanding::Superseded;
    };
    if !reads_installed(row, 5 + start, names) {
        return MemoStanding::Superseded;
    }
    MemoStanding::Computed {
        branch: BranchId::new(*branch),
        at: CommitId::from_bytes(at),
    }
}
