//! Rewrite authenticated pages through the store so decoding, rather than
//! a checksum failure, decides whether a measure can enter the tree.
use super::super::fixture::{admit, clock, config, principal, SCOPE};
use super::super::page_frames::rewritten;
use super::{insert, schema, setup, BUCKET, CELL, CELLS, OWNER, PRICE, SHEET, SUM};
use std::cell::Cell;
use worth_authz::Ability;
use worth_home::Home;
use worth_id::{Derivation, Domain, EntityId, HomeId};
use worth_relational::{Error, IndexDecl, MAIN};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};

fn descriptor() -> [u8; 32] {
    Derivation::new(Domain::Declarations)
        .fixed(&CELL.get().to_le_bytes())
        .fixed(&SUM.get().to_le_bytes())
        .u64(3)
        .fixed(&OWNER.get().to_le_bytes())
        .fixed(&BUCKET.get().to_le_bytes())
        .fixed(&PRICE.get().to_le_bytes())
        .fixed(&[7])
        .u64(0)
        .fixed(&SHEET.get().to_le_bytes())
        .fixed(&CELLS.via.to_le_bytes())
        .u64(9)
        .fixed(b"bank.cent")
        .fixed(&[1])
        .finish()
}

fn twin() -> super::Schema {
    super::builder()
        .index(super::measure("bank.cent"))
        .index(IndexDecl::GroupSum {
            aspect: worth_id::SchemaAspectId::new(15),
            sources: [OWNER, BUCKET, PRICE],
            unit: "bank.cent",
        })
        .build()
        .unwrap()
}

fn damaged(change: &str) -> (RamDisk, EntityId, EntityId) {
    let disk = RamDisk::new();
    let (home, owner) = if change == "shift" {
        let home = super::open(&disk, twin(), &clock());
        admit(&home, principal(1), SCOPE, &[Ability::Read]);
        let owner = home
            .act(MAIN, |tx| tx.create_owner(SHEET, SCOPE))
            .unwrap()
            .0;
        (home, owner)
    } else {
        setup(&disk)
    };
    admit(&home, principal(2), super::HIDDEN, &[Ability::Read]);
    let row = home
        .act(MAIN, |tx| {
            for _ in 0..95 {
                insert(tx, owner, 7, 42)?;
            }
            insert(tx, owner, 7, 42)
        })
        .unwrap()
        .0;
    home.checkpoint().unwrap();
    drop(home);
    let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
    let (store, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    if change == "manifest" {
        let pages = store.pages();
        let root = recovery.roots()[0];
        let mut bytes = pages.read(root).unwrap().to_vec();
        assert_eq!(bytes[0], 0, "inline manifest");
        bytes[8] ^= 1; // Column fingerprint immediately after the page frame.
        let top = pages.write(&bytes, &pages.children(root).unwrap()).unwrap();
        store.checkpoint(&[top], store.last_lsn()).unwrap();
        return (disk, owner, row);
    }
    let changed = Cell::new(false);
    let binding = descriptor();
    let top = rewritten(store.pages(), recovery.roots()[0], &|_, bytes, links| {
        if changed.get() {
            return;
        }
        // Inline frame and column tag, branch tag and child count, first
        // typed key (40 bytes), then adjacent length and measured count.
        if matches!(change, "child" | "sum") {
            if bytes.get(16) == Some(&1)
                && bytes.get(21..37) == Some(&owner.to_le_bytes())
                && bytes.get(37..45) == Some(&7i64.to_le_bytes())
                && !links.is_empty()
            {
                assert_eq!(bytes[61..69], bytes[69..77]);
                if change == "sum" {
                    for (offset, delta) in [(77, 1), (149, -1)] {
                        let field = &mut bytes[offset..offset + 16];
                        let amount = i128::from_le_bytes(field[..].try_into().unwrap());
                        field.copy_from_slice(&(amount + delta).to_le_bytes());
                    }
                } else {
                    bytes[69] ^= 1;
                }
                changed.set(true);
            }
            return;
        }
        let Some(at) = bytes
            .windows(34)
            .position(|w| w[0] == 6 && w[1..33] == binding && w[33] == 1)
        else {
            return;
        };
        let len = at + 34;
        assert_eq!(bytes[len..len + 8], 96u64.to_le_bytes());
        assert_eq!(bytes[len + 8..len + 16], 96u64.to_le_bytes());
        assert_eq!(bytes[len + 16..len + 32], 4032i128.to_le_bytes());
        match change {
            "shift" => {
                // Both roots and all links are identical. Swapping the complete
                // 66-byte slot records must still invalidate their positions.
                assert_eq!(bytes[at + 66], 6);
                assert_ne!(bytes[at + 1..at + 33], bytes[at + 67..at + 99]);
                bytes[at..at + 132].rotate_left(66);
            }
            "binding" => bytes[at + 1] ^= 1,
            "count" => bytes[len + 8] ^= 1,
            "zero" => bytes[len..len + 32].fill(0),
            "envelope" => bytes[len + 16..len + 32].copy_from_slice(&i128::MAX.to_le_bytes()),
            "tag" => bytes[at] = 255,
            // After the eight-byte page frame, before the tree node.
            "format" => bytes[8] ^= 1,
            "truncated" => bytes.truncate(len + 31),
            "missing" => {
                links.pop().unwrap();
            }
            "extra" => links.push(links[0]),
            _ => panic!("unknown fault"),
        }
        changed.set(true);
    });
    assert!(changed.get(), "no {change} mutation");
    store.checkpoint(&[top], store.last_lsn()).unwrap();
    (disk, owner, row)
}

#[test]
fn backup_recomputes_child_sums_even_when_the_parent_total_and_counts_match() {
    use worth_store::{BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits};
    let (disk, _, _) = damaged("sum");
    let home = super::open(&disk, schema(), &clock());
    let mut archive = BackupArchive::on_media(
        std::sync::Arc::new(RamMedia::new(&RamDisk::new())),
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
    let verified = archive.verify(receipt.id, limits).unwrap();
    assert_eq!(
        worth_home::inspect_checkpoint(
            &verified,
            receipt.cut.home,
            [2; 32],
            [3; 32],
            &schema(),
            limits
        ),
        Err(Error::Corrupt("checkpoint subtree measure"))
    );
}

#[test]
fn an_incompatible_index_page_is_rejected_only_when_the_lookup_reaches_it() {
    let (disk, owner, _) = damaged("format");
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(report.from_checkpoint);
    assert_eq!(report.checkpoint_loads, 0);
    let result = home
        .view(MAIN, principal(1), None)
        .and_then(|pin| pin.group_total(&pin, 0, owner, 7));
    assert!(matches!(
        result,
        Err(Error::Value(worth_value::Error::FingerprintMismatch { .. }))
    ));
}

#[test]
fn an_incompatible_manifest_is_rejected_before_recovery_changes_media() {
    let (disk, _, _) = damaged("manifest");
    let before = image(&disk, "");
    let result = Home::open(RamMedia::new(&disk), schema(), config(&clock()));
    assert!(matches!(
        result,
        Err(Error::Value(worth_value::Error::FingerprintMismatch { .. }))
    ));
    assert!(before == image(&disk, ""));
}

#[test]
fn malformed_root_or_slot_never_answers_or_applies_a_write() {
    for change in [
        "count",
        "zero",
        "envelope",
        "tag",
        "truncated",
        "missing",
        "extra",
        "binding",
        "shift",
    ] {
        let (disk, owner, _) = damaged(change);
        let result = Home::open(
            RamMedia::new(&disk),
            if change == "shift" { twin() } else { schema() },
            config(&clock()),
        )
        .and_then(|(home, _)| {
            let pin = home.view(MAIN, principal(1), None)?;
            if change == "binding" || change == "shift" {
                assert!(matches!(
                    home.act(MAIN, |tx| insert(tx, owner, 7, 1)),
                    Err(Error::Corrupt(_))
                ));
            }
            pin.group_total(&pin, 0, owner, 7)
        });
        assert!(
            matches!(result, Err(Error::Corrupt(_))),
            "{change}: {result:?}"
        );
    }
}

#[test]
fn bad_child_is_detected_at_first_branch_load_and_never_probed_when_hidden() {
    let (disk, owner, _) = damaged("child");
    let (home, _) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    let hidden = home.view(MAIN, principal(2), None).unwrap();
    for _ in 0..2 {
        assert_eq!(
            hidden.group_total(&hidden, 0, owner, 7),
            Err(Error::UnknownEntity(owner))
        );
    }
    let mut denied = home.begin(MAIN, Some(principal(2).into())).unwrap();
    assert_eq!(
        denied.group_total(SUM, owner, 7),
        Err(Error::UnknownEntity(owner))
    );
    let mut allowed = home.begin(MAIN, Some(principal(1).into())).unwrap();
    assert_eq!(
        allowed.group_total(SUM, owner, 7),
        Err(Error::Corrupt("group summary length"))
    );
    let visible = home.view(MAIN, principal(1), None).unwrap();
    assert_eq!(
        visible.group_total(&visible, 0, owner, 7),
        Err(Error::Corrupt("group summary length"))
    );
}

/// Every re-edit would need the cold, poisoned branch, even if it ultimately
/// wrote the same amount. Only a real value change should encounter it.
#[test]
fn unchanged_contributions_share_the_cold_root_through_a_placement_rekey() {
    use worth_value::Value;
    let (disk, owner, row) = damaged("child");
    let (home, _) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    home.act(MAIN, |tx| tx.put(row, PRICE, vec![Value::Int(42)]))
        .unwrap();
    let (_, receipt) = home
        .act(MAIN, |tx| tx.put(row, super::MEMO, vec![Value::Int(1)]))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 0);
    home.act(MAIN, |tx| tx.move_scope(owner, super::HIDDEN))
        .unwrap();
    let changed = home.act(MAIN, |tx| tx.put(row, PRICE, vec![Value::Int(43)]));
    assert!(matches!(
        changed,
        Err(Error::Corrupt("group summary length"))
    ));
}

pub(super) fn image(disk: &RamDisk, dir: &str) -> Vec<(String, Vec<u8>)> {
    use worth_store::Media;
    let mut files = Vec::new();
    for leaf in RamMedia::new(disk).list(dir).unwrap() {
        let path = if dir.is_empty() {
            leaf
        } else {
            format!("{dir}/{leaf}")
        };
        if let Some(bytes) = disk.contents(&path) {
            files.push((path, bytes));
        } else {
            files.extend(image(disk, &path));
        }
    }
    files
}
