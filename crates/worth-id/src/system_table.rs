//! The reserved system tables: every table id the platform keys its own
//! rows by, in one registry, so no two of them share an id and no declared
//! table is ever given one.
//!
//! The reserved band lies above [`TableId::MAX_DERIVED`], where no declared
//! name derives. The host's tables carry the ids their names first derived
//! in [`crate::Domain::Name`]'s `table` space, fixed here so they never
//! move; a program declaring a table on one of them is refused at assembly.

use crate::TableId;

/// One reserved system table.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SystemTable {
    /// Stand-in entities a grant on a scope is keyed by.
    ScopeTargets,
    /// Stand-in entities a grant on a branch is keyed by.
    BranchTargets,
    /// Stand-in entities a branch's protection row is keyed by.
    ProtectedBranches,
    /// Emergency (break-glass) grants.
    EmergencyGrants,
    /// Stand-in entities an approval names its target branch by.
    ApprovalTargets,
    /// The host's keyed home records.
    HostRecords,
    /// The host's governance grants.
    HostGrants,
    /// The host's registered principals.
    HostPrincipals,
    /// The host's schedule names.
    HostSchedules,
}

impl SystemTable {
    /// Every system table, in declaration order.
    pub const ALL: [Self; 9] = [
        Self::ScopeTargets,
        Self::BranchTargets,
        Self::ProtectedBranches,
        Self::EmergencyGrants,
        Self::ApprovalTargets,
        Self::HostRecords,
        Self::HostGrants,
        Self::HostPrincipals,
        Self::HostSchedules,
    ];

    /// The table's id.
    pub const fn table(self) -> TableId {
        TableId::new(match self {
            Self::ScopeTargets => u32::MAX - 1,
            Self::BranchTargets => u32::MAX - 2,
            Self::ProtectedBranches => u32::MAX - 3,
            Self::EmergencyGrants => u32::MAX - 4,
            Self::ApprovalTargets => u32::MAX - 6,
            // `name_id("table", "worth.host.record")`, and so on.
            Self::HostRecords => 0xc596_1f6d,
            Self::HostGrants => 0xbbc0_5b30,
            Self::HostPrincipals => 0x4369_cca0,
            Self::HostSchedules => 0x721e_d0ab,
        })
    }

    /// Whether the table lies in the reserved band, above every derived id.
    pub const fn reserved(self) -> bool {
        match self {
            Self::ScopeTargets
            | Self::BranchTargets
            | Self::ProtectedBranches
            | Self::EmergencyGrants
            | Self::ApprovalTargets => true,
            Self::HostRecords | Self::HostGrants | Self::HostPrincipals | Self::HostSchedules => {
                false
            }
        }
    }

    /// The system table `table` is, if it is one.
    pub fn of(table: TableId) -> Option<Self> {
        Self::ALL.into_iter().find(|system| system.table() == table)
    }
}

/// Every reserved-band table lies above [`TableId::MAX_DERIVED`], every
/// other one at or below it, and no two share an id.
const _: () = {
    let mut rest: &[SystemTable] = &SystemTable::ALL;
    while let [table, others @ ..] = rest {
        let above = table.table().get() > TableId::MAX_DERIVED.get();
        assert!(
            above == table.reserved(),
            "a system table lies outside its band"
        );
        let mut after = others;
        while let [other, tail @ ..] = after {
            assert!(
                other.table().get() != table.table().get(),
                "two system tables share an id"
            );
            after = tail;
        }
        rest = others;
    }
};
