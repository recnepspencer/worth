//! The lifecycle of one entity on a branch head, and the table stating
//! what each stage admits.

use crate::git::ConflictKind;

/// Where an entity stands on a branch head.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum EntityLifecycle {
    /// Never created on this branch.
    Absent,
    /// Created and not deleted.
    Live,
    /// Deleted; its id is never minted again.
    Deleted,
}

/// Whether writes to the entity's aspects and relations are admitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Writability {
    Writable,
    /// Refused as `Error::UnknownEntity`.
    Refused,
}

/// Where the entity's persistent names stand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameStanding {
    /// It holds no name.
    Unnamed,
    /// Its names resolve to it.
    Live,
    /// Its names are retired, each recording the id it last held.
    Retired,
}

/// How the entity can (again) become live.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Restoration {
    /// `Tx::create` (or `Tx::create_named`) mints a fresh id.
    CreateMintsFresh,
    /// It is live already.
    AlreadyLive,
    /// Only `Tx::create_named` with a name it held, which restores the
    /// exact id the retired name recorded.
    CreateNamedOnRecordedId,
}

/// What a concurrent edit on another branch meets when the two merge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditConflict {
    /// There is nothing to edit concurrently.
    NothingToEdit,
    /// Rows both sides changed to different values conflict as `kind`.
    Conflicts(ConflictKind),
}

/// What one entity stage admits.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntityStageSpec {
    pub writable: Writability,
    pub names: NameStanding,
    pub restore: Restoration,
    pub concurrent_edit: EditConflict,
}

impl EntityLifecycle {
    pub const ALL: &'static [Self] = &[Self::Absent, Self::Live, Self::Deleted];

    /// What this stage admits.
    pub const fn spec(self) -> EntityStageSpec {
        match self {
            Self::Absent => EntityStageSpec {
                writable: Writability::Refused,
                names: NameStanding::Unnamed,
                restore: Restoration::CreateMintsFresh,
                concurrent_edit: EditConflict::NothingToEdit,
            },
            Self::Live => EntityStageSpec {
                writable: Writability::Writable,
                names: NameStanding::Live,
                restore: Restoration::AlreadyLive,
                concurrent_edit: EditConflict::Conflicts(ConflictKind::BothModified),
            },
            Self::Deleted => EntityStageSpec {
                writable: Writability::Refused,
                names: NameStanding::Retired,
                restore: Restoration::CreateNamedOnRecordedId,
                concurrent_edit: EditConflict::Conflicts(ConflictKind::ModifyDelete),
            },
        }
    }
}
