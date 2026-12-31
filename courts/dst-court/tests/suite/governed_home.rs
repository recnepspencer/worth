//! A home of the governance program on its own RAM disk under a settable
//! clock, its three disclosure scopes, and the principal and grant
//! ceremony the governance simulators share. Grants are installed through
//! the home's own governance plane, never forged.

use worth_query_host::SnapshotRead;
mod clock;
mod program;

use std::sync::Arc;

use worth_query_decl::{Ability, EntityId, Rights, ScopeKey, Timestamp};
use worth_query_host::{BranchId, Grant, GrantTarget, Home, HomeId};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

pub use clock::SetClock;
pub use program::{
    Account, Chain, Chains, Debit, DelayedSetAmount, DeleteItem, EditDisclosureTwin,
    EditHiddenConflict, EditItem, EditLanding, ExceedDebitCeiling, FiledIn, Folder, Gov,
    InsertAccount, InsertCostItems, InsertDebit, InsertFolder, InsertItem, Item, ItemPages, Items,
    LinkItems, Linked, MergeHiddenChain, RefileItem, Revise, ReviseItem, SeedChain, SeedClockWorld,
    SeedDisclosureTwin, SeedHiddenConflict, SeedLanding, SeedLinkedItems, SeedTargetWriteAuth,
    Seen, SetItemAmount, SetItemCost, Tally, CEILING,
};

pub const HOME: HomeId = HomeId::from_bytes([0xD9; 16]);
/// A scope the actor of a simulator may read and write.
pub const OPEN: ScopeKey = ScopeKey::DEFAULT;
/// A scope the actor may read but not write.
pub const READONLY: ScopeKey = ScopeKey::__from_raw_storage(1);
/// A scope the actor holds no right on.
pub const SEALED: ScopeKey = ScopeKey::__from_raw_storage(2);
pub const SCOPES: [ScopeKey; 3] = [OPEN, READONLY, SEALED];
/// Every row right, sensitive fields included.
pub const ROWS: &[Ability] = &[Ability::Read, Ability::ReadSensitive, Ability::Write];
/// Every branch lifecycle right a writer and merger uses.
pub const LIFECYCLE: &[Ability] = &[
    Ability::Enter,
    Ability::Commit,
    Ability::Fork,
    Ability::Merge,
];
/// The second the simulators' clocks start at.
pub const START: i64 = 1_000_000;

/// The home on `disk` under `clock`: created on first open, recovered
/// after.
pub fn open(disk: &RamDisk, clock: &Arc<SetClock>) -> Home<Gov> {
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([0xD9; 32]))
        .birth_key(crate::suite::birth_key());
    configured_with_clock(disk, config, clock.clone())
}

pub fn configured(disk: &RamDisk, config: HomeConfig) -> Home<Gov> {
    configured_with_clock(disk, config, Arc::new(SetClock::at(START)))
}

fn configured_with_clock(disk: &RamDisk, config: HomeConfig, clock: Arc<SetClock>) -> Home<Gov> {
    worth_query_open::HomeBuilder::<Gov>::new(RamMedia::new(disk), config)
        .provide(clock)
        .bind_recipe::<Seen>(|reads, tally| {
            let mut total = 0;
            match tally {
                Tally::Amounts(items) => {
                    for &item in items {
                        if reads.exists(item)? {
                            total += reads.view(item)?.amount;
                        }
                    }
                }
                Tally::Costs(items) => {
                    for &item in items {
                        total += 1_000_000 + reads.view(item)?.cost.present().unwrap_or(0);
                    }
                }
            }
            Ok(total)
        })
        .bind_case::<Revise>(|reads, folder, _| {
            let value = reads
                .field(folder, Folder::LABEL)?
                .present()
                .ok_or_else(|| worth_query_host::Error::not_found_entity(folder.id()))?;
            Ok(reads.case(program::Revision { value }))
        })
        .bind_case::<program::ReviseItem>(|reads, item, _| {
            let value = reads
                .field(item, Item::COST)?
                .present()
                .ok_or_else(|| worth_query_host::Error::not_found_entity(item.id()))?;
            Ok(reads.case(program::Revision { value }))
        })
        .open()
        .expect("the governed home opens")
        .0
}

pub fn register(home: &Home<Gov>, name: &str) -> EntityId {
    home.govern(|tx| tx.set_principal(name.as_bytes(), true))
        .map(|(answer, _)| answer)
        .expect("registers")
}

/// Installs `label`'s grant of `abilities` to `who` on `target`.
pub fn allow(
    home: &Home<Gov>,
    label: &str,
    who: EntityId,
    abilities: &[Ability],
    target: GrantTarget,
) {
    let grant = Grant::allow(
        worth_query_host::grant_named(label.as_bytes()),
        who,
        Rights::of(abilities),
        target,
    );
    home.govern(|tx| tx.grant(&grant))
        .map(|_| ())
        .expect("grants");
}

/// Installs `label`'s deny of `abilities` to `who` on `target`.
pub fn deny(
    home: &Home<Gov>,
    label: &str,
    who: EntityId,
    abilities: &[Ability],
    target: GrantTarget,
) {
    let grant = Grant::deny(
        worth_query_host::grant_named(label.as_bytes()),
        who,
        Rights::of(abilities),
        target,
    );
    home.govern(|tx| tx.grant(&grant))
        .map(|_| ())
        .expect("denies");
}

/// Installs `label`'s grant to `who` on `target`, lapsing at `until`.
pub fn allow_until(
    home: &Home<Gov>,
    label: &str,
    who: EntityId,
    abilities: &[Ability],
    (target, until): (GrantTarget, Timestamp),
) {
    let grant = Grant::allow(
        worth_query_host::grant_named(label.as_bytes()),
        who,
        Rights::of(abilities),
        target,
    );
    home.govern(|tx| tx.grant(&grant.expiring_at(until)))
        .map(|_| ())
        .expect("grants");
}

/// Registers an administrator holding every row right on every scope, and
/// every lifecycle right and the branch-wide read of commit accounts on
/// `branch`.
pub fn administrator(home: &Home<Gov>, branch: BranchId) -> EntityId {
    let admin = register(home, "admin");
    for scope in SCOPES {
        let label = format!("admin rows {}", scope.get());
        allow(home, &label, admin, ROWS, GrantTarget::Scope(scope));
    }
    administer(home, admin, branch);
    admin
}

/// Gives `admin` every lifecycle right on `branch` and the branch-wide
/// read its commit accounts need.
pub fn administer(home: &Home<Gov>, admin: EntityId, branch: BranchId) {
    enter(home, admin, branch);
    let label = format!("{admin:?} audits {}", branch.get());
    allow(home, &label, admin, ROWS, GrantTarget::Branch(branch));
}

/// Gives `who` every lifecycle right on `branch`.
pub fn enter(home: &Home<Gov>, who: EntityId, branch: BranchId) {
    let label = format!("{who:?} enters {}", branch.get());
    allow(home, &label, who, LIFECYCLE, GrantTarget::Branch(branch));
}
