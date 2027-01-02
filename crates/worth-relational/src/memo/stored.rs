//! The durable memo layout is shared by validation, retirement and posting maintenance.
use super::MemoStanding;
use crate::readings::{reads_installed, DecodedRead, StoredReads as Fields};
use crate::rows::{memo_inputs as inputs, MemoInput};
use crate::MemoDeadline;
use crate::{Error, ReadSession, ReadSource, RecipeStamp, RecordedReads, StoredCell};
use std::collections::BTreeSet;
use worth_id::{usize_to_u64, BranchId, CommitId, EntityId, ScopeKey};
use worth_value::{RawBytes, Value};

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

/// Direct obligations retained separately so an equal child can change
/// the closure without dropping a witness shared with its parent.
#[derive(Default)]
// v2-guard: plain-data
pub struct DirectDisclosure {
    pub witnesses: BTreeSet<MemoWitness>,
    pub deadlines: BTreeSet<MemoDeadline>,
}

pub fn memo_row(
    (binding, branch, at): (&[u8; 32], BranchId, CommitId),
    (generation, name): ([u8; 32], &str),
    value: &Value,
    (inputs, witnesses, deadline_sources, direct): (
        &BTreeSet<MemoInput>,
        &BTreeSet<MemoWitness>,
        &BTreeSet<MemoDeadline>,
        Option<&DirectDisclosure>,
    ),
    reads: &RecordedReads,
    subject: Option<([u8; 32], (EntityId, usize))>,
) -> Result<Vec<Value>, Error> {
    let units = reads.units()
        + deadline_sources
            .iter()
            .map(MemoDeadline::units)
            .sum::<usize>()
        + MemoInput::units(inputs.len())
        + witnesses.iter().map(MemoWitness::units).sum::<usize>();
    if units > crate::MAX_READING_UNITS {
        return Err(corrupt());
    }
    use Value::{Bytes, UInt};
    let mut row = vec![
        Bytes(RawBytes::from_array(binding)),
        UInt(branch.get()),
        Bytes(RawBytes::from_array(&at.to_bytes())),
        Bytes(RawBytes::from_array(&generation)),
        value.clone(),
    ];
    inputs::pack(inputs, &mut row)?;
    if let Some((audience, (id, index))) = subject {
        row.extend([
            Bytes(RawBytes::from_array(&audience)),
            Value::Entity(id),
            UInt(usize_to_u64(index)),
        ]);
    }
    // The row binds the root recipe in its header.
    observations(
        &mut row,
        reads,
        Some(name),
        (witnesses, deadline_sources, direct),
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
        observations(&mut row, self, None, (witnesses, &BTreeSet::new(), None))?;
        Ok(row)
    }
}

fn observations(
    row: &mut Vec<Value>,
    reads: &RecordedReads,
    root: Option<&str>,
    // Without a direct set every obligation is the row's own.
    (witnesses, deadline_sources, direct): (
        &BTreeSet<MemoWitness>,
        &BTreeSet<MemoDeadline>,
        Option<&DirectDisclosure>,
    ),
) -> Result<(), Error> {
    use Value::{Text, UInt};
    // Inspection reads no root, so a recipe that asked itself is named too.
    let named = |r: &&RecipeStamp| Some(r.name) != root || reads.asks(r);
    for r in reads.recipes().iter().filter(named) {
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
            Text(
                if direct.is_some_and(|d| !d.witnesses.contains(w)) {
                    "inherited"
                } else {
                    "witness"
                }
                .into(),
            ),
            Value::Entity(w.entity),
            UInt(w.scope.get()),
            UInt(w.needed.0),
            UInt(usize_to_u64(w.needed.1.len())),
        ]);
        row.extend(w.needed.1.iter().copied().map(UInt));
    }
    for source in deadline_sources {
        row.extend([Text(
            if direct.is_some_and(|d| !d.deadlines.contains(source)) {
                "inherited_deadline"
            } else {
                "deadline"
            }
            .into(),
        )]);
        match source {
            MemoDeadline::Row(id) => row.push(Value::Entity(*id)),
            MemoDeadline::Output(id, aspect) => row.extend([
                Text("output_deadline".into()),
                Value::Entity(*id),
                UInt(aspect.get().into()),
            ]),
            MemoDeadline::Group(owner, aspect, key) => row.extend([
                Text("group_deadline".into()),
                Value::Entity(*owner),
                UInt(aspect.get().into()),
                Value::Bytes(RawBytes::try_new(key.as_slice())?),
            ]),
        }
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
    pub direct: DirectDisclosure,
    pub reads: RecordedReads,
    pub witnesses: BTreeSet<MemoWitness>,
    pub deadline_sources: BTreeSet<MemoDeadline>,
    pub inputs: BTreeSet<MemoInput>,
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
    let Some(start) = recipes(lookup, |i| tail.get(i), offset, |r| session.recipe(r))? else {
        return Ok(None);
    };
    let fields = tail.get(start..).ok_or_else(corrupt)?;
    let (mask, fields) = match fields {
        [Value::Int(mask), rest @ ..] => (u8::try_from(*mask).map_err(|_| corrupt())?, rest),
        _ => (0, fields),
    };
    let mut fields = Fields::new(fields);
    let mut witnesses = BTreeSet::new();
    let mut direct = DirectDisclosure::default();
    loop {
        if fields.at_answer_lookup() {
            break;
        }
        let own = fields.tagged("witness");
        if !own && !fields.tagged("inherited") {
            break;
        }
        let witness = witness(&mut fields).ok_or_else(corrupt)?;
        units += witness.units();
        if units > crate::MAX_READING_UNITS {
            return Err(corrupt());
        }
        if own {
            direct.witnesses.insert(witness.clone());
        }
        witnesses.insert(witness);
    }

    let mut deadline_sources = BTreeSet::new();
    loop {
        let own = fields.tagged("deadline");
        if !own && !fields.tagged("inherited_deadline") {
            break;
        }
        let output = fields.tagged("output_deadline");
        let group = !output && fields.tagged("group_deadline");
        let id = fields.entity().ok_or_else(corrupt)?;
        let source = if output || group {
            let aspect = worth_id::SchemaAspectId::new(
                fields
                    .uint()
                    .and_then(|v| v.try_into().ok())
                    .ok_or_else(corrupt)?,
            );
            if output {
                MemoDeadline::Output(id, aspect)
            } else {
                MemoDeadline::Group(id, aspect, fields.bytes().ok_or_else(corrupt)?)
            }
        } else {
            MemoDeadline::Row(id)
        };
        if own {
            direct.deadlines.insert(source.clone());
        }
        units += source.units();
        if units > crate::MAX_READING_UNITS || !deadline_sources.insert(source) {
            return Err(corrupt());
        }
    }
    // Charge encoded observations before streaming union can deduplicate or coarsen them.
    while !fields.is_empty() {
        let DecodedRead::Installed(read) = fields.read(names, lookup).ok_or_else(corrupt)? else {
            return Ok(None);
        };
        // A name alone cannot bind the version of a child. Its stamp
        // must have been admitted through the root or the recipe header.
        if let crate::RecordedRead::Asked { recipe, .. } = &read
            && !session.has_recipe(recipe)
        {
            return Err(corrupt());
        }
        units += read.units();
        if units > crate::MAX_READING_UNITS {
            return Err(corrupt());
        }
        session.observe(read);
    }
    Ok(Some(MemoMetadata {
        direct,
        inputs,
        witnesses,
        deadline_sources,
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
