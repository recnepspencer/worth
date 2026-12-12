//! The typed root delta: the one record the WAL holds per root change, with
//! the authority clock's reading when it was written. Live commits and
//! recovery replay apply the same records through the same code, so a
//! reopened home is the home that was written, and its clock never reads
//! earlier than any record it replays.

use worth_id::{u32_to_usize, BranchId, CommitId};
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, Value, WorthBinaryValue};

use crate::constraints::Genesis;
use crate::effects::{EffectIntent, EffectPayload};
use crate::git::{kind_of, kind_tag, Attribution, CommitKind, DurabilityPolicy, Sharing};
use crate::rows::{BranchSharingRow, LoggedWrite};
use crate::schema::InvariantSetDigest;

/// How a commit moves its branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Advance {
    UserCommit,
    Merge,
    GestureAdopt,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CommitRecord {
    pub(crate) branch: BranchId,
    pub(crate) kind: CommitKind,
    pub(crate) advance: Advance,
    pub(crate) merge_source: Option<CommitId>,
    pub(crate) undo_group: u64,
    pub(crate) writes: Vec<LoggedWrite>,
    pub(crate) home: Vec<LoggedWrite>,
    pub(crate) effects: Vec<EffectIntent>,
    /// The rule set the commit's rows are known to keep, decided when it
    /// was sealed, so replay under a newer program stamps what was checked.
    pub(crate) reconciled: InvariantSetDigest,
    pub(crate) meta: Attribution,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Move {
    Undo {
        to: CommitId,
    },
    Redo {
        to: CommitId,
    },
    /// To `to`, keeping the rule set `reconciled` the merge checked.
    FastForward {
        source: BranchId,
        to: CommitId,
        reconciled: InvariantSetDigest,
    },
    Share(Sharing),
}

/// Program identity and positional layout, in that order on both durable paths.
pub(crate) type DeclarationBinding = ([u8; 32], [u8; 32]);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RootDelta {
    /// A merge's source branch selects the private review range to retire.
    /// Only the commit record contributes to the public commit id.
    Commit(CommitRecord, Option<BranchId>),
    Move {
        branch: BranchId,
        movement: Move,
        home: Vec<LoggedWrite>,
        effects: Vec<EffectIntent>,
    },
    Fork {
        branch: BranchId,
        from: BranchId,
        durability: DurabilityPolicy,
        gesture_of: Option<BranchId>,
        /// The fork's security plane: its source's branch grants, clamped,
        /// and its protection.
        home: Vec<LoggedWrite>,
    },
    Delete {
        branch: BranchId,
        /// Global records written with the deletion.
        home: Vec<LoggedWrite>,
    },
    Home {
        writes: Vec<LoggedWrite>,
        effects: Vec<EffectIntent>,
    },
    Incarnation {
        number: u64,
        declarations: DeclarationBinding,
        bootstrap: Option<Genesis>,
    },
}

fn put_commit(out: &mut ColumnWriter, id: CommitId) -> Result<(), Error> {
    out.write(&id.to_bytes())
}

fn get_commit(input: &mut ColumnReader<'_>) -> Result<CommitId, Error> {
    Ok(CommitId::from_bytes(input.read()?))
}

fn put_branch(out: &mut ColumnWriter, branch: BranchId) -> Result<(), Error> {
    out.write(&branch.get())
}

fn get_branch(input: &mut ColumnReader<'_>) -> Result<BranchId, Error> {
    Ok(BranchId::new(input.read()?))
}

/// The wire tag of `advance`, the inverse of the decode below.
fn advance_tag(advance: Advance) -> u8 {
    match advance {
        Advance::UserCommit => 0,
        Advance::Merge => 1,
        Advance::GestureAdopt => 2,
    }
}

fn bad(what: &'static str) -> Error {
    Error::OutOfRange { what }
}

/// A sharing as its tag and every flag of its protection, one bit each.
pub(crate) fn sharing_fields(sharing: Sharing) -> (u8, u64) {
    match sharing {
        Sharing::Private => (0, 0),
        Sharing::Shared(protection) => (1, BranchSharingRow::of(protection).bits()),
    }
}

pub(crate) fn sharing_of(tag: u8, bits: u64) -> Result<Sharing, Error> {
    let row = BranchSharingRow::from_bits(bits).ok_or_else(|| bad("branch protection flags"))?;
    Ok(match (tag, bits) {
        (0, 0) => Sharing::Private,
        (1, _) => Sharing::Shared(row.protection()),
        _ => return Err(bad("branch sharing")),
    })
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

impl WorthBinaryValue for CommitRecord {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.commit_record", 5)
        .field("attribution", Attribution::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        put_branch(out, self.branch)?;
        out.write(&kind_tag(self.kind))?;
        out.write(&advance_tag(self.advance))?;
        out.write(&self.merge_source.map(CommitId::to_bytes))?;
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
            kind,
            advance,
            merge_source: input.read::<Option<[u8; 32]>>()?.map(CommitId::from_bytes),
            undo_group: input.read()?,
            writes: input.read()?,
            home: input.read()?,
            effects: get_effects(input)?,
            reconciled: InvariantSetDigest::from_bytes(input.read()?),
            meta: input.read()?,
        })
    }
}

/// One root delta with its authority clock reading in Unix micros.
pub(crate) struct LoggedDelta {
    pub(crate) clock: i64,
    pub(crate) delta: RootDelta,
}

impl WorthBinaryValue for LoggedDelta {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.logged_delta", 1)
        .field("clock", i64::FINGERPRINT)
        .field("delta", RootDelta::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 8 + RootDelta::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.clock)?;
        out.write(&self.delta)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            clock: input.read()?,
            delta: input.read()?,
        })
    }
}

impl WorthBinaryValue for RootDelta {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.root_delta", 12)
        .field("bootstrap", Option::<Genesis>::FINGERPRINT)
        .field("declarations", DeclarationBinding::FINGERPRINT)
        .field("commit", CommitRecord::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Commit(commit, source) => {
                out.write_tag_u8(0);
                out.write(commit)?;
                out.write(&source.map(BranchId::get))
            }
            Self::Move {
                branch,
                movement,
                home,
                effects,
            } => {
                out.write_tag_u8(1);
                put_branch(out, *branch)?;
                match movement {
                    Move::Undo { to } => {
                        out.write(&0u8)?;
                        put_commit(out, *to)?;
                    }
                    Move::Redo { to } => {
                        out.write(&1u8)?;
                        put_commit(out, *to)?;
                    }
                    Move::FastForward {
                        source,
                        to,
                        reconciled,
                    } => {
                        out.write(&2u8)?;
                        put_branch(out, *source)?;
                        put_commit(out, *to)?;
                        out.write(&reconciled.to_bytes())?;
                    }
                    Move::Share(sharing) => {
                        out.write(&3u8)?;
                        let (tag, bits) = sharing_fields(*sharing);
                        out.write(&tag)?;
                        out.write(&bits)?;
                    }
                }
                out.write(home)?;
                put_effects(out, effects)
            }
            Self::Fork {
                branch,
                from,
                durability,
                gesture_of,
                home,
            } => {
                out.write_tag_u8(2);
                put_branch(out, *branch)?;
                put_branch(out, *from)?;
                out.write(&(*durability == DurabilityPolicy::PowerLossDurable))?;
                out.write(&gesture_of.map(|parent| parent.get()))?;
                out.write(home)
            }
            Self::Delete { branch, home } => {
                out.write_tag_u8(3);
                put_branch(out, *branch)?;
                out.write(home)
            }
            Self::Home { writes, effects } => {
                out.write_tag_u8(4);
                out.write(writes)?;
                put_effects(out, effects)
            }
            Self::Incarnation {
                number,
                declarations,
                bootstrap,
            } => {
                out.write_tag_u8(5);
                out.write(number)?;
                out.write(declarations)?;
                out.write(bootstrap)
            }
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(match input.read_tag_u8()? {
            0 => Self::Commit(
                input.read()?,
                input.read::<Option<u64>>()?.map(BranchId::new),
            ),
            1 => {
                let branch = get_branch(input)?;
                let movement = match input.read::<u8>()? {
                    0 => Move::Undo {
                        to: get_commit(input)?,
                    },
                    1 => Move::Redo {
                        to: get_commit(input)?,
                    },
                    2 => Move::FastForward {
                        source: get_branch(input)?,
                        to: get_commit(input)?,
                        reconciled: InvariantSetDigest::from_bytes(input.read()?),
                    },
                    3 => Move::Share(sharing_of(input.read()?, input.read()?)?),
                    _ => return Err(bad("branch movement")),
                };
                Self::Move {
                    branch,
                    movement,
                    home: input.read()?,
                    effects: get_effects(input)?,
                }
            }
            2 => Self::Fork {
                branch: get_branch(input)?,
                from: get_branch(input)?,
                durability: if input.read()? {
                    DurabilityPolicy::PowerLossDurable
                } else {
                    DurabilityPolicy::MemoryOnly
                },
                gesture_of: input.read::<Option<u64>>()?.map(BranchId::new),
                home: input.read()?,
            },
            3 => Self::Delete {
                branch: get_branch(input)?,
                home: input.read()?,
            },
            4 => Self::Home {
                writes: input.read()?,
                effects: get_effects(input)?,
            },
            5 => Self::Incarnation {
                number: input.read()?,
                declarations: input.read()?,
                bootstrap: input.read()?,
            },
            _ => return Err(bad("root delta")),
        })
    }
}
