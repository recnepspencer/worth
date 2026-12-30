//! Root changes. Recovery metadata follows the hashed commit envelope.
use worth_authz::RefOrigin;
use worth_id::{u32_to_usize, BranchId, CommitId};
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};

use super::movement::{bad, get_branch, get_effects, put_branch, put_effects, Move};
use crate::constraints::{ForkGrantCeiling, Genesis};
use crate::effects::EffectIntent;
use crate::git::{kind_of, kind_tag, Attribution, CommitKind, DurabilityPolicy};
use crate::rows::LoggedWrite;
use crate::schema::{InvariantSetDigest, RelationEnds};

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
    pub kind: CommitKind,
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

/// The retained producer count fixes the ordinal prefix. The table inventory
/// includes empty tables so new writers cannot take over an existing domain.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct DeclarationBinding {
    pub program: [u8; 32],
    pub layout: [u8; 32],
    pub producers: u64,
    pub tables: std::collections::BTreeSet<u32>,
}

impl WorthBinaryValue for DeclarationBinding {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.declarations", 1)
            .__derived_field("program", <[u8; 32]>::FINGERPRINT)
            .__derived_field("layout", <[u8; 32]>::FINGERPRINT)
            .__derived_field("producers", u64::FINGERPRINT)
            .__derived_field("tables", std::collections::BTreeSet::<u32>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 32 + 32 + 8 + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.program)?;
        out.write(&self.layout)?;
        out.write(&self.producers)?;
        out.write(&self.tables)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            program: input.read()?,
            layout: input.read()?,
            producers: input.read()?,
            tables: input.read()?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RefOp {
    PublishCommit(super::logged::CommitPayload),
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
        /// Every relation edges may be written under from here on.
        relations: Vec<RelationEnds>,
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
}

impl WorthBinaryValue for RootDelta {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.root_delta", 19)
            .__derived_field("bootstrap", Option::<Genesis>::FINGERPRINT)
            .__derived_field("relations", Vec::<RelationEnds>::FINGERPRINT)
            .__derived_field("declarations", DeclarationBinding::FINGERPRINT)
            .__derived_field("commit", CommitRecord::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Transaction {
                ops,
                writes,
                effects,
            } => {
                out.write_tag_u8(0);
                out.write(&u32::try_from(ops.len()).map_err(|_| bad("ref count"))?)?;
                for op in ops {
                    op.write(out)?;
                }
                out.write(writes)?;
                put_effects(out, effects)
            }
            Self::Incarnation {
                number,
                relations,
                declarations,
                bootstrap,
            } => {
                out.write_tag_u8(1);
                out.write(number)?;
                out.write(relations)?;
                out.write(declarations)?;
                out.write(bootstrap)
            }
        }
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
                relations: input.read()?,
                declarations: input.read()?,
                bootstrap: input.read()?,
            },
            _ => return Err(bad("root delta")),
        })
    }
}

impl RefOp {
    fn write(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::PublishCommit(commit) => {
                out.write_tag_u8(0);
                out.write_column_bytes(commit.column()?)?;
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
                Self::PublishCommit(commit.into())
            }
            1 => Self::MoveRef {
                branch: get_branch(input)?,
                movement: Move::read(input)?,
            },
            tag @ (2 | 6) => Self::OpenRef {
                feature: tag == 6,
                branch: get_branch(input)?,
                from: get_branch(input)?,
                origin: if input.read()? {
                    RefOrigin::LandedCommit
                } else {
                    RefOrigin::BranchHead
                },
                durability: if input.read()? {
                    DurabilityPolicy::PowerLossDurable
                } else {
                    DurabilityPolicy::MemoryOnly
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
