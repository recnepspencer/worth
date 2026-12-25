//! Removing an artifact removes that artifact and nothing else.

use std::fs;

use worth_store::{Error, FsMedia, Media, MediaOp};

use crate::scratch_dir;

/// Each writer reopens, so none knows how an earlier one's removal went.
#[test]
fn removing_an_artifact_a_reader_has_open_frees_its_name_at_once() {
    let dir = scratch_dir("open-artifact");
    let mut readers = Vec::new();
    for round in 0..3 {
        let media = FsMedia::open(&dir).unwrap();
        fs::write(dir.join("old"), [round]).unwrap();
        readers.push(fs::File::open(dir.join("old")).unwrap());
        media.remove("old").unwrap();
        assert_eq!(media.stat("old").unwrap(), None);
        assert!(media.list("").unwrap().is_empty());
        assert_eq!(media.observer().snapshot().removals, 1);
    }
    for (round, mut reader) in (0..).zip(readers) {
        let mut kept = Vec::new();
        std::io::Read::read_to_end(&mut reader, &mut kept).unwrap();
        assert_eq!(kept, [round]);
    }
    let media = FsMedia::open(&dir).unwrap();
    media.write_at("old", 0, b"new").unwrap();
    media.remove("old").unwrap();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "nothing is left");
}

#[test]
fn removing_an_artifact_leaves_every_other_artifact_whatever_its_name() {
    let dir = scratch_dir("removal-siblings");
    let others = ["old.0.tmp", "removed-keep", "removed-old.0.tmp"];
    let media = FsMedia::open(&dir).unwrap();
    for name in others {
        media.write_at(name, 0, name.as_bytes()).unwrap();
    }
    drop(media);
    for _ in 0..2 {
        fs::write(dir.join("old"), b"old").unwrap();
        // The removal is the first thing a reopened writer does.
        let media = FsMedia::open(&dir).unwrap();
        media.remove("old").unwrap();
        assert_eq!(media.list("").unwrap(), others);
        for name in others {
            let bytes = media.read_range(name, 0, name.len()).unwrap();
            assert_eq!(bytes, name.as_bytes());
        }
    }
}

#[test]
fn removing_a_directory_is_refused_and_leaves_its_artifacts_in_place() {
    let dir = scratch_dir("removal-directory");
    let media = FsMedia::open(&dir).unwrap();
    media.atomic_replace("data/keep", b"kept").unwrap();
    assert!(matches!(
        media.remove("data"),
        Err(Error::Media {
            op: MediaOp::Remove,
            ..
        })
    ));
    assert_eq!(media.read_range("data/keep", 0, 4).unwrap(), b"kept");
    assert_eq!(media.list("").unwrap(), ["data"]);
    assert_eq!(media.observer().snapshot().removals, 0);
}

#[test]
fn an_artifact_with_the_longest_legal_name_can_be_removed() {
    let dir = scratch_dir("removal-long-name");
    let media = FsMedia::open(&dir).unwrap();
    let published = "p".repeat(242);
    media.atomic_replace(&published, b"x").unwrap();
    media.remove(&published).unwrap();
    for length in 242..=255 {
        let name = "w".repeat(length);
        media.write_at(&name, 0, b"x").unwrap();
        media.remove(&name).unwrap();
        assert_eq!(media.stat(&name).unwrap(), None, "{length} bytes");
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "nothing is left");
}
