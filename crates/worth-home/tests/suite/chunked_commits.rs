//! A home commit far past one WAL frame: one 25.8 MiB transaction, the
//! size of a CAD 34-slot `WrapCut` emission, lands as a single chunked WAL
//! record (a `Begin`, its `Cont`s and an `End`, all of one LSN), and a cold
//! reopen, after a clean close or after power loss, replays it whole: the
//! same head and every row byte-for-byte.

use worth_id::EntityId;
use worth_relational::{MAIN, SPILL_THRESHOLD_BYTES};
use worth_store::{Media, RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::{clock, label, open, schema, LABEL};

/// The transaction's text payload: 25.8 MB.
const TOTAL: usize = 25_800_000;
const MIB: usize = 1 << 20;
const SLICE: usize = 4 * MIB;

/// `(lsn, kind)` of every WAL frame on `disk`, in segment order.
fn wal_frames(disk: &RamDisk) -> Vec<(u64, u8)> {
    let media = RamMedia::new(disk);
    let mut names = media.list("wal").unwrap();
    names.sort();
    let mut found = Vec::new();
    for name in names {
        let bytes = disk.contents(&format!("wal/{name}")).unwrap();
        let mut at = 40;
        while at + 24 <= bytes.len() {
            let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            let lsn = u64::from_le_bytes(bytes[at + 8..at + 16].try_into().unwrap());
            found.push((lsn, bytes[at + 20]));
            at += 24 + len;
        }
    }
    found
}

/// Labels whose names add up to [`TOTAL`] bytes, each at most the longest
/// a row holds in place: a longer one would leave the record.
fn names() -> Vec<String> {
    let mut left = TOTAL;
    let mut names = Vec::new();
    while left > 0 {
        let len = left.min(SPILL_THRESHOLD_BYTES - 1);
        let tag = format!("{:08}", names.len());
        names.push(format!("{tag}{}", "w".repeat(len - tag.len())));
        left -= len;
    }
    names
}

#[test]
fn a_25_8_mib_commit_lands_as_one_chunked_record_and_cold_reopens_with_its_head() {
    for power_loss in [false, true] {
        let (disk, time) = (RamDisk::new(), clock());
        let home = open(&disk, schema(), &time);
        let before = wal_frames(&disk);
        let names = names();
        let mut tx = home.begin(MAIN, None).unwrap();
        let nodes: Vec<EntityId> = names
            .iter()
            .enumerate()
            .map(|(rank, name)| label(&mut tx, name, rank as i64))
            .collect();
        let outcome = home.commit(tx);
        assert!(
            matches!(outcome, worth_home::CommitOutcome::Committed(_)),
            "{outcome:?}"
        );
        let head = home.branch(MAIN).unwrap().head();
        // Everything the commit logged is one LSN, chunked.
        let logged: Vec<(u64, u8)> = wal_frames(&disk)[before.len()..].to_vec();
        let kinds: Vec<u8> = logged.iter().map(|&(_, kind)| kind).collect();
        let chunks = kinds.len();
        assert!(chunks >= TOTAL.div_ceil(SLICE), "{kinds:?}");
        assert_eq!(kinds[0], 3, "{kinds:?}");
        assert!(kinds[1..chunks - 1].iter().all(|&k| k == 4), "{kinds:?}");
        assert_eq!(kinds[chunks - 1], 5, "{kinds:?}");
        assert!(logged.iter().all(|&(lsn, _)| lsn == logged[0].0));
        if power_loss {
            disk.crash();
            drop(home);
        } else {
            home.close().unwrap();
            drop(home);
        }
        let reopened = open(&disk, schema(), &time);
        assert_eq!(reopened.branch(MAIN).unwrap().head(), head, "{power_loss}");
        let mut view = reopened.begin(MAIN, None).unwrap();
        for ((node, name), rank) in nodes.iter().zip(&names).zip(0_i64..) {
            assert_eq!(
                view.get(*node, LABEL).unwrap(),
                Some(vec![Value::text(name.as_str()), Value::Int(rank)]),
                "{power_loss}: row {rank}"
            );
        }
    }
}
