//! Root changes. Recovery metadata follows the hashed commit envelope.
use worth_authz::RefOrigin;
use worth_id::{u32_to_usize, BranchId, CommitId};
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, Value, WorthBinaryValue};

use super::movement::{bad, get_branch, put_branch, Move};
use crate::constraints::{ForkGrantCeiling, Genesis};
use crate::effects::{EffectIntent, EffectPayload};
use crate::git::{kind_of, kind_tag, Attribution, CommitKind, DurabilityPolicy};
use crate::rows::LoggedWrite;
use crate::schema::InvariantSetDigest;

/// How a commit moves its branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Advance {
    UserCommit,
    Merge,
    GestureAdopt,
}

#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct CommitRecord {
    pub branch: BranchId,
    pub(crate) kind: CommitKind,
    pub advance: Advance,
    /// Immutable input to a merge or pick (only merges extend graph/clock).
    pub(crate) source: Option<CommitId>,
    pub(crate) undo_group: u64,
    pub(crate) derived: crate::derived::DerivedDelta,
    pub writes: Vec<LoggedWrite>,
    pub home: Vec<LoggedWrite>,
    pub effects: Vec<EffectIntent>,
    /// Rule set checked at seal time for replay under newer programs.
    pub(crate) reconciled: InvariantSetDigest,
    pub meta: Attribution,
}

/// Program identity and positional layout, in that order on both durable paths.
pub type DeclarationBinding = ([u8; 32], [u8; 32]);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RefOp {
    PublishCommit(Box<CommitRecord>),
    MoveRef {
        branch: BranchId,
        movement: Move,
    },
    OpenRef {
        feature: bool,
        branch: BranchId,
        from: BranchId,
        origin: RefOrigin,
        durability: DurabilityPolicy,
        gesture_of: Option<BranchId>,
        pinned: bool,
        ceiling: ForkGrantCeiling,
    },
    CloseRef {
        branch: BranchId,
    },
    UpdateGestureLink {
        branch: BranchId,
        gesture: Option<BranchId>,
    },
    SetSharing {
        branch: BranchId,
        sharing: crate::git::Sharing,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RootDelta {
    /// A single landing and any number of ref edits. Publication rows
    /// are outside the hashed commit so they can name its exact id.
    Transaction {
        ops: Vec<RefOp>,
        writes: Vec<LoggedWrite>,
        effects: Vec<EffectIntent>,
    },
    Incarnation {
        number: u64,
        declarations: DeclarationBinding,
        bootstrap: Option<Genesis>,
    },
}

/// The wire tag of `advance`, the inverse of the decode below.
fn advance_tag(advance: Advance) -> u8 {
    match advance {
        Advance::UserCommit => 0,
        Advance::Merge => 1,
        Advance::GestureAdopt => 2,
    }
}

fn put_effects(out: &mut ColumnWriter, effects: &[EffectIntent]) -> Result<(), Error> {
    let count = u32::try_from(effects.len()).map_err(|_| bad("effect count"))?;
    out.write(&count)?;
    for effect in effects {
        out.write(&effect.destination)?;
        out.write(&effect.operation)?;
        out.write(&match &effect.payload {
            EffectPayload::Inline(bytes) => Value::Bytes(bytes.clone()),
            EffectPayload::Blob(blob) => Value::blob(*blob),
        })?;
    }
    Ok(())
}

fn get_effects(input: &mut ColumnReader<'_>) -> Result<Vec<EffectIntent>, Error> {
    let count: u32 = input.read()?;
    let mut effects = Vec::with_capacity(u32_to_usize(count).min(64));
    for _ in 0..count {
        let destination = input.read()?;
        let operation = input.read()?;
        let payload = match input.read::<Value>()? {
            Value::Bytes(bytes) => EffectPayload::Inline(bytes),
            Value::Blob(blob) => EffectPayload::Blob(*blob),
            Value::Bool(_)
            | Value::Int(_)
            | Value::UInt(_)
            | Value::Float(_)
            | Value::Decimal(_)
            | Value::BigInt(_)
            | Value::Text(_)
            | Value::Date(_)
            | Value::Timestamp(_)
            | Value::Entity(_)
            | Value::Name(_)
            | Value::Secret(_)
            | Value::Stamp(_) => return Err(bad("effect payload")),
        };
        effects.push(EffectIntent {
            destination,
            operation,
            payload,
        });
    }
    Ok(effects)
}

impl CommitRecord {
    pub fn merge_source(&self) -> Option<CommitId> {
        self.source.filter(|_| self.advance == Advance::Merge)
    }
}

impl WorthBinaryValue for CommitRecord {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.commit_record", 6)
            .__derived_field("attribution", Attribution::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        put_branch(out, self.branch)?;
        out.write(&kind_tag(self.kind))?;
        out.write(&advance_tag(self.advance))?;
        out.write(&self.source.map(CommitId::to_bytes))?;
        out.write(&self.undo_group)?;
        out.write(&self.writes)?;
        out.write(&self.home)?;
        put_effects(out, &self.effects)?;
        out.write(&self.reconciled.to_bytes())?;
        out.write(&self.meta)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let branch = get_branch(input)?;
        let kind = kind_of(input.read()?)?;
        let advance = match input.read::<u8>()? {
            0 => Advance::UserCommit,
            1 => Advance::Merge,
            2 => Advance::GestureAdopt,
            _ => return Err(bad("commit advance")),
        };
        Ok(Self {
            branch,
            derived: Default::default(),
            kind,
            advance,
            source: input.read::<Option<[u8; 32]>>()?.map(CommitId::from_bytes),
            undo_group: input.read()?,
            writes: input.read()?,
            home: input.read()?,
            effects: get_effects(input)?,
            reconciled: InvariantSetDigest::from_bytes(input.read()?),
            meta: input.read()?,
        })
    }
}
impl RootDelta {
    pub fn transaction(ops: Vec<RefOp>, writes: Vec<LoggedWrite>) -> Self {
        Self::Transaction {
            ops,
            writes,
            effects: Vec::new(),
        }
    }

    pub fn ops(&self) -> &[RefOp] {
        match self {
            Self::Transaction { ops, .. } => ops,
            Self::Incarnation { .. } => &[],
        }
    }

    pub fn commit(&self) -> Option<&CommitRecord> {
        match self.ops().first() {
            Some(RefOp::PublishCommit(c)) => Some(c),
            _ => None,
        }
    }
    pub(super) fn encode_with_commit(
        &self,
        out: &mut ColumnWriter,
        encoded_commit: Option<&worth_value::ColumnBytes<CommitRecord>>,
    ) -> Result<(), Error> {
        match self {
            Self::Transaction {
                ops,
                writes,
                effects,
            } => {
                out.write_tag_u8(0);
                out.write(&u32::try_from(ops.len()).map_err(|_| bad("ref count"))?)?;
                for (index, op) in ops.iter().enumerate() {
                    op.write_with(out, (index == 0).then_some(encoded_commit).flatten())?;
                }
                out.write(writes)?;
                put_effects(out, effects)
            }
            Self::Incarnation {
                number,
                declarations,
                bootstrap,
            } => {
                out.write_tag_u8(1);
                out.write(number)?;
                out.write(declarations)?;
                out.write(bootstrap)
            }
        }
    }
}

impl WorthBinaryValue for RootDelta {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.root_delta", 17)
            .__derived_field("bootstrap", Option::<Genesis>::FINGERPRINT)
            .__derived_field("declarations", DeclarationBinding::FINGERPRINT)
            .__derived_field("commit", CommitRecord::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        self.encode_with_commit(out, None)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(match input.read_tag_u8()? {
            0 => {
                let count: u32 = input.read()?;
                let mut ops = Vec::with_capacity(u32_to_usize(count).min(16));
                for _ in 0..count {
                    ops.push(RefOp::read(input)?);
                }
                Self::Transaction {
                    ops,
                    writes: input.read()?,
                    effects: get_effects(input)?,
                }
            }
            1 => Self::Incarnation {
                number: input.read()?,
                declarations: input.read()?,
                bootstrap: input.read()?,
            },
            _ => return Err(bad("root delta")),
        })
    }
}

impl RefOp {
    fn write_with(
        &self,
        out: &mut ColumnWriter,
        encoded_commit: Option<&worth_value::ColumnBytes<CommitRecord>>,
    ) -> Result<(), Error> {
        match self {
            Self::PublishCommit(commit) => {
                out.write_tag_u8(0);
                match encoded_commit {
                    Some(pre) => out.write_column_bytes(pre)?,
                    None => out.write(commit.as_ref())?,
                }
                out.write(&commit.derived.explicit())?;
                if commit.derived.explicit() {
                    commit.derived.write(out)?;
                }
                Ok(())
            }
            Self::MoveRef { branch, movement } => {
                out.write_tag_u8(1);
                put_branch(out, *branch)?;
                movement.write(out)
            }
            Self::OpenRef {
                feature,
                branch,
                from,
                origin,
                durability,
                gesture_of,
                pinned,
                ceiling,
            } => {
                out.write_tag_u8(if *feature { 6 } else { 2 });
                put_branch(out, *branch)?;
                put_branch(out, *from)?;
                out.write(&(*origin == RefOrigin::LandedCommit))?;
                out.write(&(*durability == DurabilityPolicy::PowerLossDurable))?;
                out.write(pinned)?;
                let (head, domain) = ceiling.stored();
                out.write(&head)?;
                for id in domain {
                    out.write(&id.get())?;
                }
                out.write(&gesture_of.map(BranchId::get))
            }
            Self::CloseRef { branch } => {
                out.write_tag_u8(3);
                put_branch(out, *branch)
            }
            Self::UpdateGestureLink { branch, gesture } => {
                out.write_tag_u8(4);
                put_branch(out, *branch)?;
                out.write(&gesture.map(BranchId::get))
            }
            Self::SetSharing { branch, sharing } => {
                out.write_tag_u8(5);
                put_branch(out, *branch)?;
                let (tag, bits) = super::movement::sharing_fields(*sharing);
                out.write(&tag)?;
                out.write(&bits)
            }
        }
    }

    fn read(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(match input.read_tag_u8()? {
            0 => {
                let mut commit: CommitRecord = input.read()?;
                if input.read()? {
                    commit.derived = crate::derived::DerivedDelta::read(input)?;
                }
                Self::PublishCommit(Box::new(commit))
            }
            1 => Self::MoveRef {
                branch: get_branch(input)?,
                movement: Move::read(input)?,
            },
            tag @ (2 | 6) => Self::OpenRef {
                feature: tag == 6,
                branch: get_branch(input)?,
                from: get_branch(input)?,
                origin: match input.read()? {
                    true => RefOrigin::LandedCommit,
                    false => RefOrigin::BranchHead,
                },
                durability: match input.read()? {
                    true => DurabilityPolicy::PowerLossDurable,
                    false => DurabilityPolicy::MemoryOnly,
                },
                pinned: input.read()?,
                ceiling: get_ceiling(input)?,
                gesture_of: input.read::<Option<u64>>()?.map(BranchId::new),
            },
            3 => Self::CloseRef {
                branch: get_branch(input)?,
            },
            4 => Self::UpdateGestureLink {
                branch: get_branch(input)?,
                gesture: input.read::<Option<u64>>()?.map(BranchId::new),
            },
            5 => Self::SetSharing {
                branch: get_branch(input)?,
                sharing: super::movement::sharing_of(input.read()?, input.read()?)?,
            },
            _ => return Err(bad("ref operation")),
        })
    }
}
fn get_ceiling(input: &mut ColumnReader<'_>) -> Result<ForkGrantCeiling, Error> {
    let head = input.read()?;
    let count = ForkGrantCeiling::stored_count(head).ok_or_else(|| bad("fork grant ceiling"))?;
    let domain = (0..count)
        .map(|_| input.read())
        .collect::<Result<Vec<u64>, _>>()?;
    ForkGrantCeiling::from_stored(head, domain).ok_or_else(|| bad("fork grant ceiling"))
}
