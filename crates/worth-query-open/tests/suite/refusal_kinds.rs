//! A consumer acts on what kind of refusal it met without reading its
//! text: `Error::kind`, the kind its owner's spec row states, names an
//! authorization, a protection, a graph law, a stale plan, a taken name or
//! a malformed value, and it never tells a row withheld from the reader
//! from a row that never existed. Storage and digest refusals reach a
//! front-door `Result` through `?` with their owners' rows.

use worth_query_decl::{BranchProtection, ScopeKey};
use worth_query_host::{
    Acted, ApprovalDigest, Error, RefusalKind, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::FsMedia;

use super::fixture::{
    editor_home, principal, ram_home, text, Cad, CadOp, CadOps, CadResult, EditCad, OWNER, VIEWER,
};

fn kind<T>(result: Result<T, Error>) -> RefusalKind {
    match result {
        Ok(_) => panic!("the front door admitted what it should refuse"),
        Err(error) => error.kind(),
    }
}

fn edit(session: &Session<Cad>, ops: Vec<CadOp>) -> Result<CadResult, Error> {
    let acted = session.act(Run::fresh(EditCad {
        batch: CadOps { ops },
    }));
    acted.and_then(Acted::executed).map(|(answer, _)| answer)
}

fn insert_op(scope: Option<u64>, name: &str, x: i64, y: i64) -> CadOp {
    CadOp::InsertPart {
        scope,
        name: text(name),
        x,
        y,
        cost: None,
        notes: None,
    }
}

#[test]
fn a_withheld_row_and_a_row_that_never_existed_are_one_kind() {
    let (home, editor) = editor_home();
    let hidden = edit(
        &editor,
        vec![insert_op(
            Some(ScopeKey::__from_raw_storage(1).get()),
            "hidden",
            1,
            1,
        )],
    )
    .unwrap()
    .parts[0];
    let undone = edit(&editor, vec![insert_op(None, "undone", 1, 1)])
        .unwrap()
        .parts[0];
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let pinned = viewer.pin().unwrap();
    assert_eq!(kind(pinned.view(hidden)), RefusalKind::NotFound);
    assert_eq!(kind(pinned.view(undone)), RefusalKind::NotFound);
    assert_eq!(
        kind(editor.pin().unwrap().view(undone)),
        RefusalKind::NotFound
    );
}

#[test]
fn authorization_protection_and_graph_law_refusals_are_told_apart() {
    let (home, editor) = editor_home();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let written = edit(&viewer, vec![insert_op(None, "by a viewer", 1, 1)]);
    assert_eq!(kind(written), RefusalKind::Authz);

    let res = edit(
        &editor,
        vec![
            insert_op(None, "a", 1, 1),
            insert_op(None, "b", 2, 2),
            CadOp::RelateAttachedLastToLastTwo,
        ],
    )
    .unwrap();
    let (a, b) = (res.parts[0], res.parts[1]);
    let cycle = edit(&editor, vec![CadOp::RelateAttached { from: b, to: a }]);
    assert_eq!(kind(cycle), RefusalKind::GraphLaw);

    let release = editor.branches().create("release/1.0").unwrap();
    editor.branches().switch(release).unwrap();
    let direct = edit(&editor, vec![insert_op(None, "direct", 1, 1)]);
    assert_eq!(kind(direct), RefusalKind::Protection);
    let protection = worth_query_ops::OpsHome::new(&home)
        .governance()
        .protection(release)
        .unwrap();
    assert_eq!(
        protection,
        BranchProtection::open()
            .forbid_direct_writes()
            .forbid_delete()
    );
}

#[test]
fn a_stale_merge_plan_and_a_taken_name_are_stale_and_conflict() {
    let home = ram_home();
    let editor = home.session(principal(&home, "owner", OWNER)).unwrap();
    let feature = editor.branches().create("feature").unwrap();
    editor.branches().switch(feature).unwrap();
    edit(&editor, vec![insert_op(None, "first", 1, 1)]).unwrap();
    editor.branches().switch(MAIN).unwrap();
    let planned = editor
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap()
        .digest()
        .unwrap();
    editor.branches().switch(feature).unwrap();
    edit(&editor, vec![insert_op(None, "second", 1, 1)]).unwrap();
    editor.branches().switch(MAIN).unwrap();
    let merged = editor.branches().merge_branch(feature, Some(planned), None);
    assert_eq!(kind(merged), RefusalKind::Stale);
    assert_eq!(
        kind(editor.branches().create("feature")),
        RefusalKind::Conflict
    );
    assert_eq!(
        kind(editor.branches().lookup("absent")),
        RefusalKind::NotFound
    );
}

/// A digest read back from a UI or CLI, parsed in a front-door function.
fn parsed(text: &str) -> Result<ApprovalDigest, Error> {
    Ok(text.parse::<ApprovalDigest>()?)
}

/// Opens a directory home's media in a front-door function.
fn media(path: &std::path::Path) -> Result<FsMedia, Error> {
    Ok(FsMedia::open(path)?)
}

#[test]
fn storage_and_digest_refusals_reach_a_front_door_result_through_the_question_mark() {
    // The digest's own refusal row, not a merge-history conflict.
    let malformed = parsed("zz").map(drop).unwrap_err();
    let spec = malformed.spec();
    assert_eq!(spec.code, "MERGE_MALFORMED_PLAN_DIGEST");
    assert_eq!(
        (spec.kind, spec.http_status),
        (RefusalKind::Validation, 400)
    );
    assert_eq!(malformed.kind(), spec.kind);
    let digest = ApprovalDigest::from_bytes([9; 32]);
    assert_eq!(parsed(&digest.to_string()).unwrap(), digest);
    let file = std::env::temp_dir().join(format!("worth-refusal-kinds-{}", std::process::id()));
    std::fs::write(&file, b"a file, not a directory").unwrap();
    let opened = media(&file);
    std::fs::remove_file(&file).unwrap();
    let refusal = opened.map(drop).unwrap_err();
    assert!(
        matches!(refusal, ref e if e.code().starts_with("STORE_")),
        "{refusal:?}"
    );
}
