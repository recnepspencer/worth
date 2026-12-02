//! S24 tie-in: content a review's source authored travels inside its archive,
//! is admitted with the import, and is never left dangling.
use worth_query_host::facade::branches::{BranchName, BranchRequestKey, ProposeOutcome};
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use crate::branch_merge_dx::archive_transport::{
    content_entries, resealed, sections, without_content, SavedDirectory,
};

use super::{program, CreateSketch, Sketches, SolveInput, Store};

#[test]
fn an_archived_payload_is_readmitted_with_its_import_and_a_missing_one_refuses() {
    let sketches = Sketches::open(Store::Directory, "archive-content-import");
    sketches.create(41, b"shared outline", SolveInput::Unsolved);
    let path = sketches.path.clone().unwrap();
    sketches
        .home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    let origin = SavedDirectory::save(&path);
    let source = Sketches {
        home: program::open(&sketches.clock, Some(&path)),
        ..sketches
    };
    let payload = b"offline authored binary\0\xff";
    let archive = {
        let session = source.session();
        let branches = session.branches();
        let main = session.branch();
        let base = branches.observe(main).unwrap();
        let name = BranchName::new("offline").unwrap();
        let side = branches
            .create_branch(main, &name, base.revision())
            .unwrap();
        source
            .session()
            .on_branch(side.branch())
            .run(CreateSketch {
                drawing: program::DRAWING,
                sketch: 42,
                outline: payload.to_vec(),
                solve: SolveInput::Unsolved,
            })
            .unwrap();
        let key = BranchRequestKey::new("content-import").unwrap();
        let outcome = branches.propose_merge(main, base.revision(), side.branch(), key);
        let ProposeOutcome::Proposed(proposal) = outcome.unwrap() else {
            panic!("the content addition has a clean draft");
        };
        branches.export_review_archive(proposal.id()).unwrap()
    };
    source
        .home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    let target = Sketches {
        home: program::open(&source.clock, Some(&origin.restore())),
        ..source
    };

    let (packet, delta) = sections(&archive);
    assert_eq!(content_entries(&delta).len(), 1, "the payload travels");
    let missing = resealed(&archive, None, (&packet, &without_content(&delta)));
    let mut corrupt = delta.clone();
    let (at, length) = content_entries(&delta)[0];
    corrupt[at + 36 + length - 1] ^= 1;
    let corrupt = resealed(&archive, None, (&packet, &corrupt));
    for forged in [missing, corrupt] {
        let session = target.session();
        let refused = session
            .branches()
            .import_review_archive(&forged.bytes, forged.digest)
            .err()
            .expect("refused");
        assert!(format!("{refused:?}").contains("Content"), "{refused:?}");
    }

    {
        let session = target.session();
        let branches = session.branches();
        let main = session.branch();
        let at = branches.observe(main).unwrap().revision();
        let imported = branches
            .import_review_archive(archive.bytes(), archive.digest())
            .unwrap();
        let reviewed = branches.review_packet(imported.id()).unwrap().digest();
        let key = BranchRequestKey::new("approve-content").unwrap();
        branches
            .approve_merge(main, &imported, reviewed, at, key)
            .unwrap();
    }
    let target = target.reopen();
    assert_eq!(target.content(41).outline, b"shared outline");
    assert_eq!(target.content(42).outline, payload);
}
