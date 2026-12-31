//! Commit malformed logical records through Store so the outer WAL frame
//! is valid. Relational admission must refuse without reserving an epoch.

use super::initial_owner::grants;
use super::{
    config, in_directory, open, refused, CreateOnly, Drive, ExistingOnly, FsMedia, Path, HOME,
};
use crate::suite::fixture::sized;
use worth_query_decl::Rights;
use worth_query_host::GrantTarget;
use worth_store::{Durability, Store, StoreConfig};

fn store(path: &Path) -> (Store, worth_store::Recovery) {
    Store::open(FsMedia::open(path).unwrap(), StoreConfig::new(HOME)).unwrap()
}

fn incarnation(name: &str, rights: &[(GrantTarget, Rights)]) -> Vec<u8> {
    let mut payload = Vec::new();
    in_directory(name, |path| {
        let (home, _) = sized(worth_query_open::HomeBuilder::<Drive>::directory(
            path,
            CreateOnly,
            config(HOME),
        ))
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
    // Column fingerprint, authority clock, tag, incarnation, the count and
    // three words of the one declared relation, declarations.
    const RELATIONS: usize = 8 + 8 + 1 + 8;
    // Program and layout, producer count and two declared tables.
    const OPTION: usize = RELATIONS + 4 + 3 * 4 + 64 + 8 + 4 + 2 * 4;
    const STANDING: usize = OPTION + 1 + 4;
    assert_eq!(record[16], 1);
    assert_eq!(record[RELATIONS..RELATIONS + 4], 1_u32.to_le_bytes());
    assert_eq!(record[OPTION], 1);
    assert_eq!(record[OPTION + 1..STANDING], 3_u32.to_le_bytes());
    assert_eq!(record[STANDING], 1); // Home scope
    for (name, offset, byte, refusal) in [
        ("unknown-delta", 16, 2, "REL_VALUE"),
        ("non-genesis", 17, 2, "REL_CORRUPT"),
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
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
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
        let (home, _) = sized(worth_query_open::HomeBuilder::<Drive>::directory(
            path,
            CreateOnly,
            config(HOME),
        ))
        .initial_owner(b"creator", grants())
        .open()
        .unwrap();
        let actor = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(b"creator")
            .unwrap()
            .0;
        let session = home.session(actor).unwrap();
        worth_query_ops::OpsHome::new(&home)
            .fork_environment(&session, "preview")
            .unwrap();
        worth_query_ops::OpsHome::new(&home)
            .fork_feature(&session, "feature")
            .unwrap();
        drop(session);
        drop(home);
        let (_, recovery) = store(path);
        log.extend(
            recovery
                .records()
                .iter()
                .map(|record| record.payload().to_vec()),
        );
    });
    let [genesis, fork, feature] = log.as_slice() else {
        panic!("genesis and two atomic forks")
    };
    // One OpenRef, then branch, source, origin, durability and pin.
    assert_eq!(fork[16..22], [0, 1, 0, 0, 0, 2]);
    assert_eq!(feature[16..22], [0, 1, 0, 0, 0, 6]);
    const ORIGIN: usize = 22 + 8 + 8;
    const CLASS: usize = ORIGIN + 2;
    assert_eq!((fork[ORIGIN], fork[CLASS]), (0, 0));
    for (name, offset, value) in [
        ("unknown-operation", 21, Some(7)),
        ("unknown-origin", ORIGIN, Some(2)),
        ("missing-landing", ORIGIN, Some(1)),
        ("unknown-class", CLASS, Some(2)),
        ("missing-class", CLASS, None),
    ] {
        in_directory(name, |path| {
            let mut bad = fork.clone();
            match value {
                Some(byte) => bad[offset] = byte,
                None => bad.truncate(offset),
            }
            append(path, genesis);
            append(path, &bad);
            let refusal = if name == "missing-landing" {
                "REL_CORRUPT"
            } else {
                "REL_VALUE"
            };
            refused(path, ExistingOnly, HOME, refusal);
        });
    }
}
