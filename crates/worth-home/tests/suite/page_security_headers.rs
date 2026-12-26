//! Every page frame carries the S.5.1 security header, and this build opens
//! only the plaintext, local one: a checkpoint whose page names another key
//! scope, key version, tenant or authenticity class, or ends inside its
//! header, is refused as corrupt on reopen, never read as plaintext.

use worth_home::Home;
use worth_id::HomeId;
use worth_relational::Error;
use worth_store::{Media, RamDisk, RamMedia, Store, StoreConfig};

use super::fixture::{clock, config, labelled, open, schema};

/// Where each header field lies in a page frame: after the frame tag, the
/// key scope, the four key version bytes, the tenant and the authenticity
/// class.
const FIELDS: [(&str, usize); 4] = [
    ("key scope", 1),
    ("key version", 2),
    ("tenant", 6),
    ("authenticity class", 7),
];

/// Replaces the top page of the checkpoint on `disk` by `forge` of its
/// bytes, written as a page of its own.
fn rewrite_top(disk: &RamDisk, forge: impl Fn(&mut Vec<u8>)) {
    let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
    let (store, recovery) = Store::open(RamMedia::new(disk), config).unwrap();
    let mut roots = recovery.roots().to_vec();
    let pages = store.pages();
    let mut bytes = pages.read(roots[0]).unwrap().to_vec();
    forge(&mut bytes);
    roots[0] = pages
        .write(&bytes, &pages.children(roots[0]).unwrap())
        .unwrap();
    store.checkpoint(&roots, store.last_lsn()).unwrap();
}

/// A checkpointed home whose checkpoint's top page is replaced by
/// `forge` of its bytes, written as a page of its own.
fn reopened_with(forge: impl Fn(&mut Vec<u8>)) -> Result<Home, Error> {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    labelled(&home, "kept", 4);
    home.checkpoint().unwrap();
    drop(home);
    rewrite_top(&disk, forge);
    Home::open(RamMedia::new(&disk), schema(), config(&clock)).map(|(home, _)| home)
}

#[test]
fn a_page_naming_a_header_this_build_does_not_open_is_refused_as_corrupt() {
    assert!(
        reopened_with(|_| ()).is_ok(),
        "the page rewritten as it was reopens"
    );
    for (field, at) in FIELDS {
        let refused = reopened_with(|bytes| bytes[at] ^= 1).map(|_| ());
        assert!(
            matches!(refused, Err(Error::Corrupt(_))),
            "{field}: {refused:?}"
        );
    }
}

#[test]
fn a_page_ending_inside_its_header_is_refused_as_corrupt() {
    for kept in 1..8 {
        let refused = reopened_with(|bytes| bytes.truncate(kept)).map(|_| ());
        assert!(
            matches!(refused, Err(Error::Corrupt(_))),
            "{kept} bytes: {refused:?}"
        );
    }
}

#[test]
fn a_layout_only_checkpoint_is_refused_by_fingerprint() {
    const LAYOUT_V7: u64 = 727_449_033_177_860_264;
    let result = reopened_with(|bytes| {
        // Inline tag and security header, then the manifest fingerprint.
        assert_eq!(bytes[0], 0);
        bytes[8..16].copy_from_slice(&LAYOUT_V7.to_le_bytes());
        bytes.drain(16..48); // v7 had no program digest.
    });
    assert!(matches!(
        result,
        Err(Error::Value(worth_value::Error::FingerprintMismatch {
            found: LAYOUT_V7,
            ..
        }))
    ));
}

/// Every file the disk holds, with its bytes.
fn files(disk: &RamDisk) -> Vec<(String, Vec<u8>)> {
    let media = RamMedia::new(disk);
    let (mut dirs, mut files) = (vec![String::new()], Vec::new());
    while let Some(dir) = dirs.pop() {
        for name in media.list(dir.trim_end_matches('/')).unwrap() {
            let path = format!("{dir}{name}");
            match disk.contents(&path) {
                Some(bytes) => files.push((path, bytes)),
                None => dirs.push(format!("{path}/")),
            }
        }
    }
    files
}

#[test]
fn a_checkpoint_of_another_manifest_is_refused_and_left_as_it_was() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    labelled(&home, "kept", 4);
    home.checkpoint().unwrap();
    drop(home);
    // Inline tag and security header, then the manifest fingerprint.
    rewrite_top(&disk, |bytes| bytes[8] ^= 1);
    let before = files(&disk);
    for part in ["manifest", "wal/"] {
        assert!(before.iter().any(|(path, _)| path.starts_with(part)));
    }
    let refused = Home::open(RamMedia::new(&disk), schema(), config(&clock)).map(drop);
    assert!(
        matches!(
            refused,
            Err(Error::Value(worth_value::Error::FingerprintMismatch { .. }))
        ),
        "{refused:?}"
    );
    assert!(files(&disk) == before, "the refused open wrote a file");
}
