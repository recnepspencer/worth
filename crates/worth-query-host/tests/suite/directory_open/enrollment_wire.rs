//! Commit malformed logical records through Store so the outer WAL frame
//! is valid. Relational admission must refuse without reserving an epoch.

use super::initial_owner::grants;
use super::{
    config, in_directory, open, refused, CreateOnly, Drive, ExistingOnly, FsMedia, Home, Path, HOME,
};
use worth_query_host::{GrantTarget, Rights};
use worth_store::{Durability, Store, StoreConfig};

fn store(path: &Path) -> (Store, worth_store::Recovery) {
    Store::open(FsMedia::open(path).unwrap(), StoreConfig::new(HOME)).unwrap()
}

fn incarnation(name: &str, rights: &[(GrantTarget, Rights)]) -> Vec<u8> {
    let mut payload = Vec::new();
    in_directory(name, |path| {
        let (home, _) = Home::<Drive>::directory(path, CreateOnly, config(HOME))
            .initial_owner(b"creator", rights.iter().copied())
            .open()
            .unwrap();
        drop(home);
        let (_, recovery) = store(path);
        let [first] = recovery.records() else {
            panic!("one durable incarnation")
        };
        payload = first.payload().to_vec();
    });
    payload
}

fn append(path: &Path, payload: &[u8]) {
    let (store, _) = store(path);
    store
        .commit(payload, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
}

#[test]
fn only_canonical_genesis_can_enroll() {
    let [scope, branch] = grants();
    let record = incarnation("ordered", &[scope, branch]);
    assert_eq!(record, incarnation("reversed", &[branch, scope]));
    // Column fingerprint, authority clock, tag, class, incarnation, declarations.
    const OPTION: usize = 8 + 8 + 1 + 1 + 8 + 64;
    const STANDING: usize = OPTION + 1 + 4;
    assert_eq!(record[16], 5);
    assert_eq!(record[OPTION], 1);
    assert_eq!(record[OPTION + 1..STANDING], 3_u32.to_le_bytes());
    assert_eq!(record[STANDING], 1); // Home scope
    for (name, offset, byte, refusal) in [
        ("wrong-class", 17, 0, "REL_VALUE"),
        ("non-genesis", 18, 2, "REL_CORRUPT"),
        ("invalid-option", OPTION, 2, "REL_VALUE"),
        ("branch-row", STANDING, 0, "REL_VALUE"),
        (
            "foreign-cluster",
            STANDING + 1,
            record[STANDING + 1] ^ 1,
            "REL_VALUE",
        ),
        (
            "wrong-owner",
            STANDING + 9 + 4,
            record[STANDING + 13] ^ 1,
            "REL_VALUE",
        ),
    ] {
        in_directory(name, |path| {
            let mut damaged = record.clone();
            damaged[offset] = byte;
            append(path, &damaged);
            refused(path, ExistingOnly, HOME, refusal);
        });
    }
}

#[test]
fn a_second_bootstrap_is_refused_after_wal_or_checkpoint() {
    let record = incarnation("bootstrap", &grants());
    for checkpoint in [false, true] {
        in_directory("second-bootstrap", |path| {
            append(path, &record);
            if checkpoint {
                let (home, _) = open(path, ExistingOnly, HOME).unwrap();
                home.checkpoint().unwrap();
            }
            append(path, &record);
            refused(path, ExistingOnly, HOME, "REL_CORRUPT");
        });
    }
}

// Split at a real single-grant record boundary. Each malformed list still
// has three individually valid, authored Home writes and a valid checksum.
#[test]
fn replay_requires_strict_grant_order_and_distinct_targets() {
    let [scope, branch] = grants();
    let both = incarnation("both", &[scope, branch]);
    let one = incarnation("one", &[scope]);
    let width = both.len() - one.len();
    let (prefix, rows) = both.split_at(one.len() - width);
    let (first, second) = rows.split_at(width);
    assert!(one.ends_with(first));
    assert_ne!(first, second);
    for (name, replacement) in [
        ("unordered", [second, first]),
        ("duplicate", [first, first]),
    ] {
        in_directory(name, |path| {
            let [a, b] = replacement;
            append(path, &[prefix, a, b].concat());
            refused(path, ExistingOnly, HOME, "REL_VALUE");
        });
    }
}

#[test]
fn a_missing_or_unknown_fork_class_refuses_open_before_any_write() {
    let mut log = Vec::new();
    in_directory("fork-class", |path| {
        let (home, _) = Home::<Drive>::directory(path, CreateOnly, config(HOME))
            .initial_owner(b"creator", grants())
            .open()
            .unwrap();
        let actor = home.governance().find_principal(b"creator").unwrap().0;
        home.fork_environment(&home.session(actor).unwrap(), "preview")
            .unwrap();
        drop(home);
        let (_, recovery) = store(path);
        log.extend(
            recovery
                .records()
                .iter()
                .map(|record| record.payload().to_vec()),
        );
    });
    let [genesis, fork] = log.as_slice() else {
        panic!("genesis and one atomic fork")
    };
    // Fingerprint, clock, fork tag, branch id, source id, durability.
    const CLASS: usize = 8 + 8 + 1 + 8 + 8 + 1;
    assert_eq!((fork[16], fork[CLASS]), (2, 0));
    for name in ["unknown-class", "missing-class"] {
        in_directory(name, |path| {
            let mut bad = fork.clone();
            if name == "unknown-class" {
                bad[CLASS] = 2; // Neither a plain branch nor a pin.
            } else {
                bad.truncate(CLASS);
            }
            append(path, genesis);
            append(path, &bad);
            refused(path, ExistingOnly, HOME, "REL_VALUE");
        });
    }
}
