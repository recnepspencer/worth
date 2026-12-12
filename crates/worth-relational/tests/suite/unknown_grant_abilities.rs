//! Unknown persisted rights are corrupt on either grant effect. In particular,
//! narrowing a deny could disclose a row covered by a broader allow.

use worth_authz::{Ability, AbilityId, Grant, GrantTarget, Rights};
use worth_id::{EntityId, HomeId, TableId};
use worth_relational::{Error, Home, MAIN};
use worth_store::{PageRef, PagedNodeStore, RamDisk, RamMedia, Store, StoreConfig};

use super::fixture::{admit, clock, config, label, open, principal, schema, SCOPE};

const READER: u64 = 61;
/// The rights the planted grant holds: a mask no other row of the home
/// stores, so its bytes are found exactly once.
const PLANTED: &[Ability] = &[
    Ability::Read,
    Ability::Reveal,
    Ability::Approve,
    Ability::Delete,
    Ability::Custom(AbilityId::slot::<63>()),
];
/// The mask of [`PLANTED`], and the same with bit 12 set: the first bit
/// no built-in ability of this build holds.
const KNOWN: u64 = 1 | 1 << 2 | 1 << 5 | 1 << 11;
const UNKNOWN: u64 = KNOWN | 1 << 12;

/// The stored `(builtin mask, allow)` prefix of a grant row: a `UInt`
/// tagged `2`, then a `Bool` tagged `0`.
fn grant_bytes(mask: u64, allow: bool) -> Vec<u8> {
    let mut bytes = vec![2];
    bytes.extend_from_slice(&mask.to_le_bytes());
    bytes.extend_from_slice(&[0, u8::from(allow)]);
    bytes
}

/// Rewrites every page under `page` holding `from` to hold `to` instead,
/// counting the places rewritten.
fn forge(pages: &PagedNodeStore, page: PageRef, (from, to): (&[u8], &[u8])) -> (PageRef, usize) {
    let mut bytes = pages.read(page).unwrap().to_vec();
    let (mut children, mut found) = (Vec::new(), 0);
    for child in pages.children(page).unwrap() {
        let (child, below) = forge(pages, child, (from, to));
        children.push(child);
        found += below;
    }
    while let Some(at) = bytes.windows(from.len()).position(|w| w == from) {
        bytes[at..at + from.len()].copy_from_slice(to);
        found += 1;
    }
    match found {
        0 => (page, 0),
        _ => (pages.write(&bytes, &children).unwrap(), found),
    }
}

/// A checkpointed home where `READER` may read the shared scope and holds
/// the planted grant on one node, the node, and the disk it lives on.
fn planted(allow: bool) -> (RamDisk, EntityId) {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let node = home
        .act(MAIN, |tx| {
            let node = label(tx, "guarded", 1);
            let id = EntityId::new(TableId::new(95), 1, 0);
            let (rights, target) = (Rights::of(PLANTED), GrantTarget::Entity(node));
            let grant = match allow {
                true => Grant::allow(id, principal(READER), rights, target),
                false => Grant::deny(id, principal(READER), rights, target),
            };
            tx.grant(&grant)?;
            Ok(node)
        })
        .unwrap()
        .0;
    home.checkpoint().unwrap();
    drop(home);
    (disk, node)
}

fn corrupt_record_hits(disk: &RamDisk, from: &[u8], to: &[u8], expected: usize) {
    assert_eq!(from.len(), to.len());
    let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
    let (store, recovery) = Store::open(RamMedia::new(disk), config).unwrap();
    let mut roots = recovery.roots().to_vec();
    let mut found = 0;
    for root in &mut roots {
        let (forged, at) = forge(store.pages(), *root, (from, to));
        (*root, found) = (forged, found + at);
    }
    assert_eq!(found, expected, "the planted record count matches");
    store.checkpoint(&roots, store.last_lsn()).unwrap();
}

fn corrupt_record(disk: &RamDisk, from: &[u8], to: &[u8]) {
    corrupt_record_hits(disk, from, to, 1);
}

fn corrupt_grant(disk: &RamDisk, allow: bool) {
    corrupt_record(
        disk,
        &grant_bytes(KNOWN, allow),
        &grant_bytes(UNKNOWN, allow),
    );
}

/// Reopens `disk` after setting the unknown bit in the planted grant row,
/// and answers whether `READER` sees `node`.
fn reread_with_unknown_bit(disk: &RamDisk, node: EntityId, allow: bool) -> Result<bool, Error> {
    corrupt_grant(disk, allow);
    let (home, _) = Home::open(RamMedia::new(disk), schema(), config(&clock()))?;
    home.view(MAIN, principal(READER), None)?.exists(node)
}

#[test]
fn rights_of_rejects_unknown_builtin_bits_on_persisted_allows_and_denies() {
    for allow in [false, true] {
        let (disk, node) = planted(allow);
        let refused = reread_with_unknown_bit(&disk, node, allow);
        assert!(
            matches!(refused, Err(Error::Corrupt(_))),
            "allow={allow}: {refused:?}"
        );
    }
}

#[test]
fn rights_of_preserves_the_highest_custom_slot_after_reopen() {
    let (disk, node) = planted(true);
    let home = open(&disk, schema(), &clock());
    let grants = home.grants_on(GrantTarget::Entity(node)).unwrap();
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].rights(), Rights::of(PLANTED));
}

#[test]
fn backup_inspection_rejects_an_unknown_right_on_a_deny() {
    use std::sync::Arc;
    use worth_store::{BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits};

    let (disk, _) = planted(false);
    corrupt_grant(&disk, false);
    let home = open(&disk, schema(), &clock());
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let limits = RecoveryLimits::default();
    let request = BackupRequest {
        attempt: [1; 32],
        deployment: [2; 32],
        limits,
    };
    let receipt = home.backup(&mut archive, request, [3; 32]).unwrap();
    let base = archive.verify(receipt.id, limits).unwrap();
    let checked = worth_relational::inspect_checkpoint(
        &base,
        receipt.cut.home,
        [2; 32],
        [3; 32],
        &schema(),
        limits,
    );
    assert!(matches!(
        checked,
        Err(Error::Corrupt("unknown built-in ability"))
    ));
}

#[test]
fn break_glass_audit_with_unknown_right_is_corrupt_instead_of_absent() {
    use super::emergency_elevation::{request, responder_on, TTL};
    use worth_relational::BreakGlassAudit;
    let disk = RamDisk::new();
    let (home, _, _) = responder_on(&disk, true);
    let elevation = home.activate_break_glass(&request(TTL)).unwrap();
    let id = elevation.receipt.effects()[0];
    let record = home.effect(id).unwrap();
    let audit = BreakGlassAudit::of(&record).unwrap().unwrap();
    home.checkpoint().unwrap();
    drop(home);
    // Replace only the audit payload, leaving the grant itself valid.
    let wire = |mask: u64| {
        worth_value::encode_column(&(
            audit.principal,
            (
                audit.grant,
                (
                    audit.branch.get(),
                    (
                        (mask, 0_u64),
                        (audit.activated, (audit.expires, audit.reason.clone())),
                    ),
                ),
            ),
        ))
        .unwrap()
        .into_vec()
    };
    corrupt_record(&disk, &wire(1), &wire(1 | (1 << 12)));
    let home = open(&disk, schema(), &clock());
    assert!(matches!(
        BreakGlassAudit::of(&home.effect(id).unwrap()),
        Err(Error::Corrupt("unknown built-in ability"))
    ));
}

#[test]
fn backup_inspection_rejects_an_unknown_right_on_a_branch_grant() {
    use std::sync::Arc;
    use worth_store::{BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits};

    for allow in [false, true] {
        let (disk, clock) = (RamDisk::new(), clock());
        let home = open(&disk, schema(), &clock);
        home.act(MAIN, |tx| {
            let id = EntityId::new(TableId::new(95), 2, 0);
            let (rights, target) = (Rights::of(PLANTED), GrantTarget::Branch(MAIN));
            let grant = match allow {
                true => Grant::allow(id, principal(READER), rights, target),
                false => Grant::deny(id, principal(READER), rights, target),
            };
            tx.grant(&grant)
        })
        .unwrap();
        home.checkpoint().unwrap();
        drop(home);
        corrupt_record_hits(
            &disk,
            &grant_bytes(KNOWN, allow),
            &grant_bytes(UNKNOWN, allow),
            2,
        );
        let home = open(&disk, schema(), &clock);
        let mut archive = BackupArchive::on_media(
            Arc::new(RamMedia::new(&RamDisk::new())),
            DirectoryMode::CreateOnly,
        )
        .unwrap();
        let limits = RecoveryLimits::default();
        let request = BackupRequest {
            attempt: [4; 32],
            deployment: [5; 32],
            limits,
        };
        let receipt = home.backup(&mut archive, request, [6; 32]).unwrap();
        let base = archive.verify(receipt.id, limits).unwrap();
        let checked = worth_relational::inspect_checkpoint(
            &base,
            receipt.cut.home,
            [5; 32],
            [6; 32],
            &schema(),
            limits,
        );
        assert!(
            matches!(checked, Err(Error::Corrupt("unknown built-in ability"))),
            "allow={allow}: {checked:?}"
        );
    }
}
