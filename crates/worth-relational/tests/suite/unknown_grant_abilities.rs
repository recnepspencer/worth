//! A grant row holding a built-in ability this build does not know, as a
//! newer build or a rotted image would write it: an allow keeps the rights
//! this build knows, which only narrows it, while a deny is refused as
//! corrupt wherever it is decided, since dropping the bit would narrow the
//! deny and open what it withholds.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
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

/// Reopens `disk` after setting the unknown bit in the planted grant row,
/// and answers whether `READER` sees `node`.
fn reread_with_unknown_bit(disk: &RamDisk, node: EntityId, allow: bool) -> Result<bool, Error> {
    {
        let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
        let (store, recovery) = Store::open(RamMedia::new(disk), config).unwrap();
        let (from, to) = (grant_bytes(KNOWN, allow), grant_bytes(UNKNOWN, allow));
        let mut roots = recovery.roots().to_vec();
        let mut found = 0;
        for root in &mut roots {
            let (forged, at) = forge(store.pages(), *root, (&from, &to));
            (*root, found) = (forged, found + at);
        }
        assert_eq!(found, 1, "the planted grant row is stored once");
        store.checkpoint(&roots, store.last_lsn()).unwrap();
    }
    let (home, _) = Home::open(RamMedia::new(disk), schema(), config(&clock()))?;
    home.view(MAIN, principal(READER), None)?.exists(node)
}

#[test]
fn an_allow_holding_an_unknown_built_in_ability_keeps_what_it_knows() {
    let (disk, node) = planted(true);
    assert!(reread_with_unknown_bit(&disk, node, true).unwrap());
}

#[test]
fn a_deny_holding_an_unknown_built_in_ability_is_refused_as_corrupt() {
    let (disk, node) = planted(false);
    let refused = reread_with_unknown_bit(&disk, node, false);
    assert!(matches!(refused, Err(Error::Corrupt(_))), "{refused:?}");
}
