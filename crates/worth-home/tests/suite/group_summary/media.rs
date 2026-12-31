//! Rewrite authenticated pages through the store so decoding, rather than
//! a checksum failure, decides whether a measure can enter the tree.
use super::super::fixture::{admit, clock, config, principal, SCOPE};
use super::super::page_frames::rewritten;
use super::{insert, schema, setup, BUCKET, CELL, CELLS, OWNER, PRICE, SHEET, SUM};
use std::cell::Cell;
use worth_authz::Ability;
use worth_home::Home;
use worth_id::{Derivation, Domain, EntityId, HomeId};
use worth_relational::{Error, MAIN};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{Value, WorthBinaryValue};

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
        .u64(worth_value::ExactSum::<i64>::FINGERPRINT.wire_tag())
        .u64(1)
        .u64(0)
        .finish()
}

fn twin() -> super::Schema {
    super::builder()
        .reduction(super::measure("bank.cent"))
        .reduction(worth_relational::ReductionPlan::new::<super::Amount>(
            worth_id::SchemaAspectId::new(15),
            "bank.cent",
            vec![OWNER, BUCKET, PRICE],
            1,
            0,
        ))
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
        // Identify typed summaries in a branch by the registered wire
        // fingerprint. Member keys are variable-width and include order.
        if matches!(change, "child" | "sum") {
            let tag = worth_value::ExactSum::<i64>::FINGERPRINT
                .wire_tag()
                .to_le_bytes();
            if bytes.get(16) == Some(&1)
                && bytes.get(21..37) == Some(&owner.to_le_bytes())
                && !links.is_empty()
            {
                let offsets: Vec<_> = bytes
                    .windows(8)
                    .enumerate()
                    .filter_map(|(i, w)| (w == tag).then_some(i))
                    .collect();
                if offsets.len() < 2 {
                    return;
                }
                let first = offsets[0];
                assert_eq!(bytes[first - 12..first - 4], bytes[first + 9..first + 17]);
                if change == "sum" {
                    for (start, delta) in [(first, 1), (offsets[1], -1)] {
                        let field = &mut bytes[start + 17..start + 33];
                        let amount = i128::from_le_bytes(field[..].try_into().unwrap());
                        field.copy_from_slice(&(amount + delta).to_le_bytes());
                    }
                } else {
                    bytes[first + 9] ^= 1;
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
        assert_eq!(bytes[len + 21..len + 29], 96u64.to_le_bytes());
        assert_eq!(bytes[len + 29..len + 45], 4032i128.to_le_bytes());
        match change {
            "shift" => {
                // Both roots and all links are identical. Swapping the complete
                // 79-byte slot records must still invalidate their positions.
                assert_eq!(bytes[at + 79], 6);
                assert_ne!(bytes[at + 1..at + 33], bytes[at + 80..at + 112]);
                bytes[at..at + 158].rotate_left(79);
            }
            "binding" => bytes[at + 1] ^= 1,
            "count" => bytes[len + 21] ^= 1,
            "zero" => bytes[len..len + 8].fill(0),
            "envelope" => bytes[len + 29..len + 45].copy_from_slice(&i128::MAX.to_le_bytes()),
            "tag" => bytes[at] = 255,
            // After the eight-byte page frame, before the tree node.
            "format" => bytes[8] ^= 1,
            "truncated" => bytes.truncate(len + 44),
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
        .and_then(|pin| super::read(&pin, &pin, owner, 7));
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
            super::read(&pin, &pin, owner, 7)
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
            super::read(&hidden, &hidden, owner, 7),
            Ok(worth_value::Reduced::Undisclosed)
        );
    }
    let mut denied = home.begin(MAIN, Some(principal(2).into())).unwrap();
    assert_eq!(
        denied.group_total(SUM, owner, &[Value::Int(7)]),
        Err(Error::UnknownEntity(owner))
    );
    let mut allowed = home.begin(MAIN, Some(principal(1).into())).unwrap();
    assert_eq!(
        allowed.group_total(SUM, owner, &[Value::Int(7)]),
        Err(Error::Corrupt("reduction summary length"))
    );
    let visible = home.view(MAIN, principal(1), None).unwrap();
    assert_eq!(
        super::read(&visible, &visible, owner, 7),
        Err(Error::Corrupt("reduction summary length"))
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
        Err(Error::Corrupt("reduction summary length"))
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

#[test]
fn reduction_backup_charges_each_tree_once_and_restores_at_the_exact_limit() {
    use std::sync::Arc;
    use worth_home::{inspect_checkpoint, HomeConfig, LaterAuthority, Restored};
    use worth_store::{BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits, StoreSource};

    let (home, owner) = setup(&RamDisk::new());
    home.act(MAIN, |tx| insert(tx, owner, 7, 42)).unwrap();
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
    let cut = receipt.cut;
    let inspect = |limits| inspect_checkpoint(&base, cut.home, [2; 32], [3; 32], &schema(), limits);
    // Home rows and two grant postings per grant. Three commits each have
    // an ID and an ordinal. The owner and populated snapshots hold 2 and
    // 6 rows. One derived projection has four reads and two target entries.
    let home_rows = 3 + 2 * 2 + 2; // One birth counter per authored table.
    let history = 3 * 2 + 2 + 6;
    let projection = 4 + 2;
    let exact = home_rows + history + projection + 1; // One reduction member.
    assert_eq!(inspect(limits).unwrap().entries, exact);
    let bounded = RecoveryLimits {
        max_entries: exact,
        ..limits
    };
    assert_eq!(inspect(bounded).unwrap().entries, exact);
    let short = RecoveryLimits {
        max_entries: exact - 1,
        ..limits
    };
    assert_eq!(
        inspect(short),
        Err(Error::Corrupt("checkpoint entry limit"))
    );
    let chain = archive.verify_base(receipt.id, bounded).unwrap();
    let restore = |limits| {
        Home::restore(
            StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new()))),
            schema(),
            HomeConfig::new(HomeId::from_bytes([53; 16]), clock()),
            (cut.home, [2; 32], [3; 32]),
            (&chain, chain.point(cut.through).unwrap(), limits),
            LaterAuthority::Refuse,
        )
    };
    assert!(matches!(
        restore(short),
        Err(Error::Corrupt("checkpoint entry limit"))
    ));
    let Restored::Child(child, _) = restore(bounded).unwrap() else {
        panic!("no later revocations")
    };
    assert_eq!(super::total(&child, owner, 7), (1, 42));
}
