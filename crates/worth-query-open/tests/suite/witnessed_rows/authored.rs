//! A designer publishes under a case, borrowing read access to a supplier.
use worth_query_ops::OpsReadExt;
mod movements;
mod restoration;
use super::*;
use crate::suite::fixture::Ordinal;
use crate::suite::fixture::{Drawing, Held, Seen, EDITOR, OWNER, VIEWER};
use std::io::Read;
use worth_query_decl::{BlobField, WorthQuery};
use worth_query_host::{Pace, RowChange, SnapshotRead};

#[derive(WorthEntity)]
#[worth(name = "yard.chunk", witnessed)]
pub struct Chunk {
    pub gap: u64,
    pub data: Option<BlobField<Drawing>>,
}

#[derive(WorthQuery)]
#[worth(name = "yard.chunks", from = Chunk, public, order_by(gap))]
pub struct Chunks;

fn user(w: &World, name: &str, case: &[Ability], supplier: &[Ability]) -> Session<Yard> {
    let who = entrant(&w.home, name);
    grant(
        &w.home,
        (&format!("{name} branch"), who),
        OWNER,
        GrantTarget::Branch(MAIN),
    );
    for (scope, rights) in [(OWNERS[0], case), (OWNERS[1], supplier)] {
        if !rights.is_empty() {
            grant(
                &w.home,
                (&format!("{name} {}", scope.get()), who),
                rights,
                GrantTarget::Scope(scope),
            );
        }
    }
    w.home.session(who).unwrap()
}

fn publish(w: &World, writer: &Session<Yard>, gap: u64) -> Result<EntityRef<Chunk>, Error> {
    let mut upload = writer.upload_blob()?;
    upload.push(&gap.to_le_bytes())?;
    let ticket = upload.commit()?;
    let blob = worth_query_decl::InlineBytes::new(
        worth_query_decl::lowering::encode_column(&ticket)
            .unwrap()
            .into_vec(),
    )
    .unwrap();
    let [case, supplier, _] = w.parts;
    writer
        .act(Run::fresh(EditAs {
            subject: case,
            ops: worth_query_decl::BoundedVec::new(vec![YardOp::InsertWitnessedChunkWithBlob {
                key: worth_query_decl::InlineBytes::new(b"field").unwrap(),
                gap,
                witnesses: vec![supplier.id(), supplier.id()],
                blob,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .map(|(out, _)| out.chunks[0])
}

fn bytes(pin: &PinnedSnapshot<Yard>, id: EntityRef<Chunk>) -> Result<Vec<u8>, Error> {
    let mut result = Vec::new();
    pin.open_blob(id, Chunk::DATA)?
        .unwrap()
        .read_to_end(&mut result)
        .unwrap();
    Ok(result)
}

#[derive(Debug, PartialEq)]
struct Observation {
    gaps: Vec<u64>,
    open: Result<Vec<u8>, String>,
    live: Seen,
    diff: Vec<RowChange>,
}

fn observe(scopes: &[ScopeKey], gap: u64) -> Observation {
    let w = apart(false, scopes);
    edit_ops(
        &w.author,
        vec![YardOp::SetGap {
            part: w.parts[1],
            gap,
        }],
    );
    let writer = user(&w, "designer", EDITOR, VIEWER);
    let mut live = Held::new(w.reader.live(Chunks, Pace::immediate()).unwrap());
    assert_eq!(live.poll(), Seen::Rows(0));
    let before = w.pin();
    let id = publish(&w, &writer, gap).unwrap();
    let pin = w.pin();
    let gaps = pin
        .query(Chunks)
        .unwrap()
        .rows()
        .iter()
        .map(|row| row.decode().unwrap().gap)
        .collect();
    let open = bytes(&pin, id);
    assert_eq!(pin.exists(id).unwrap(), scopes.len() == 2);
    if scopes.len() < 2 {
        assert!(matches!(open, Err(ref __e) if __e.not_found() == Some(id.id())));
    }
    Observation {
        gaps,
        open: open.map_err(|e| format!("{e:?}")),
        live: live.poll(),
        diff: pin.diff_from(&before).unwrap(),
    }
}

#[test]
fn supplier_data_changes_only_the_joint_readers_row_and_blob() {
    for scopes in [&OWNERS[..0], &OWNERS[..1], &OWNERS[1..2], &OWNERS[..2]] {
        let a = observe(scopes, 7);
        let b = observe(scopes, 13);
        if scopes.len() == 2 {
            for (seen, gap) in [(a, 7u64), (b, 13)] {
                assert_eq!(seen.gaps, [gap]);
                assert_eq!(seen.open.unwrap(), gap.to_le_bytes());
                assert_eq!(seen.live, Seen::Rows(1));
                assert_eq!(seen.diff.len(), 1);
            }
        } else {
            assert_eq!(a, b);
            assert!(a.gaps.is_empty() && a.diff.is_empty());
            assert_eq!(a.live, Seen::Quiet);
        }
    }
}

#[test]
fn writes_require_the_subject_and_reading_each_contributor() {
    let w = apart(false, &OWNERS[..2]);
    for writer in [
        user(&w, "blind", EDITOR, &[]),
        user(&w, "viewer", VIEWER, VIEWER),
    ] {
        assert!(
            matches!(publish(&w, &writer, 7), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
        );
    }
    let case = w.parts[0];
    let act = |subject, id| {
        w.author.act(Run::fresh(EditAs {
            subject,
            ops: worth_query_decl::BoundedVec::new(vec![YardOp::DeleteChunk { chunk: id }])
                .unwrap(),
        }))
    };
    assert!(w
        .author
        .act(Run::fresh(EditAs {
            subject: case,
            ops: worth_query_decl::BoundedVec::new(vec![YardOp::InsertUnwitnessedChunk { gap: 7 }])
                .unwrap(),
        }))
        .is_err());
    let id = publish(&w, &w.author, 7).unwrap();
    assert!(act(w.parts[1], id).is_err());
    assert_eq!(bytes(&w.pin(), id).unwrap(), 7u64.to_le_bytes());
    act(case, id).unwrap();
    assert!(
        matches!(bytes(&w.pin(), id), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
    );
}

#[test]
fn a_supplier_can_delete_without_seeing_the_dependent() {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let writer = user(&w, "designer", EDITOR, VIEWER);
    let id = publish(&w, &writer, 7).unwrap();
    assert!(!supplier.pin().unwrap().exists(id).unwrap());
    assert!(w.pin().exists(id).unwrap());
    edit_ops(&supplier, vec![YardOp::DeletePart { part: w.parts[1] }]);
    for reader in [&w.reader, &writer] {
        let pin = reader.pin().unwrap();
        assert!(!pin.exists(id).unwrap());
        assert!(
            matches!(bytes(&pin, id), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
        );
    }
}

fn branch(w: &World) -> BranchId {
    let source = w.author.branches().create("feature").unwrap();
    let who = w.author.principal();
    grant(
        &w.home,
        ("feature", who),
        OWNER,
        GrantTarget::Branch(source),
    );
    grant(&w.home, ("merge", who), OWNER, GrantTarget::Branch(MAIN));
    w.author.branches().switch(source).unwrap();
    source
}

#[test]
fn protected_merge_approval_requires_all_contributors_and_ordinary_changes() {
    use worth_query_decl::{BranchProtection, PurposeId};

    let w = apart(false, &OWNERS);
    let source = branch(&w);
    let row = publish(&w, &w.author, 7).unwrap();
    edit_ops(
        &w.author,
        vec![YardOp::SetGap {
            part: w.parts[2],
            gap: 21,
        }],
    );
    w.author.branches().switch(MAIN).unwrap();
    let governance = worth_query_ops::OpsHome::new(&w.home).governance();
    let protection = BranchProtection::open()
        .forbid_direct_writes()
        .require_distinct_approver();
    governance.protect(MAIN, protection).unwrap();
    let reviewer = w.reader.with_purpose(Some(PurposeId::new(1)));
    let who = reviewer.principal();
    grant(
        &w.home,
        ("approve", who),
        &[Ability::Approve],
        GrantTarget::Branch(MAIN),
    );
    grant(&w.home, ("enter", who), &[], GrantTarget::Branch(source));
    let branches = reviewer.branches();
    let main = w.author.branches();
    let before = reviewer.pin().unwrap().commit();
    for scope in OWNERS {
        let target = GrantTarget::Scope(scope);
        let label = format!("reader in {}", scope.get());
        w.home
            .govern(|tx| tx.revoke(target, worth_query_host::grant_named(label.as_bytes())))
            .unwrap();
        let before_pin = reviewer.pin().unwrap();
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let landed_chunks = review
            .with_candidate(|p| p.diff_from(&before_pin))
            .unwrap()
            .into_iter()
            .filter(|r| r.row == <Chunk as worth_query_decl::lowering::WorthRow>::ROW_NAME)
            .count();
        assert_eq!(landed_chunks == 0, scope != OWNERS[2]);
        assert!(matches!(
            branches.approve(review.proposal().unwrap()).map_err(worth_query_runtime::error_into_inner),
            Err(worth_query_runtime::ErrorInner::Authz(e)) if matches!(*e, worth_authz::Error::RowsOutOfReach {
                ability: Ability::Read, ..
            })
        ));
        grant(&w.home, (&label, who), VIEWER, target);
    }
    let before_pin = reviewer.pin().unwrap();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let landed_chunks = review
        .with_candidate(|p| p.diff_from(&before_pin))
        .unwrap()
        .into_iter()
        .filter(|r| r.row == <Chunk as worth_query_decl::lowering::WorthRow>::ROW_NAME)
        .count();
    assert_eq!(landed_chunks, 1);
    let digest = Some(review.digest().unwrap());
    assert!(matches!(
        main.merge_branch(source, digest, None),
        Err(ref __e) if __e.code() == "AUTHZ_APPROVER_REQUIRED"));
    assert_eq!(reviewer.pin().unwrap().commit(), before);
    let approval = branches.approve(review.proposal().unwrap()).unwrap();
    main.merge_branch(source, digest, Some(&approval)).unwrap();
    let pin = reviewer.pin().unwrap();
    assert_eq!(bytes(&pin, row).unwrap(), 7u64.to_le_bytes());
    assert_eq!(pin.get_row(w.parts[2]).unwrap().unwrap().gap, 21);
}

#[test]
fn landing_and_cold_reopen_preserve_the_joint_blob_or_drop_it_with_a_lost_witness() {
    for lost in [false, true] {
        let disk = RamDisk::new();
        let w = on(&disk, false, &OWNERS[..2]);
        let partial = user(&w, "partial", VIEWER, &[]).principal();
        let both = w.reader.principal();
        let source = branch(&w);
        let id = publish(&w, &w.author, 7).unwrap();
        w.author.branches().switch(MAIN).unwrap();
        if lost {
            edit_ops(&w.author, vec![YardOp::DeletePart { part: w.parts[1] }]);
        } else {
            edit_ops(
                &w.author,
                vec![YardOp::SetGap {
                    part: w.parts[2],
                    gap: 21,
                }],
            );
        }
        w.author
            .branches()
            .merge_branch(source, None, None)
            .unwrap();
        assert_eq!(w.pin().exists(id).unwrap(), !lost);
        worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
        drop(w);
        disk.crash();
        let home = open(&disk, false);
        for who in [both, partial] {
            let pin = home.session(who).unwrap().pin().unwrap();
            if !lost && who == both {
                assert_eq!(bytes(&pin, id).unwrap(), 7u64.to_le_bytes());
            } else {
                assert!(
                    matches!(bytes(&pin, id), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
                );
            }
        }
    }
}

#[test]
fn picking_and_reverting_keep_the_witness_set_attached() {
    let w = apart(false, &OWNERS[..2]);
    branch(&w);
    let id = publish(&w, &w.author, 7).unwrap();
    let commit = w.author.pin().unwrap().commit();
    w.author.branches().switch(MAIN).unwrap();
    w.author.branches().cherry_pick(commit).unwrap();
    assert_eq!(bytes(&w.pin(), id).unwrap(), 7u64.to_le_bytes());
    w.author.branches().revert_commit(w.pin().commit()).unwrap();
    assert!(!w.pin().exists(id).unwrap());
}

#[derive(WorthEntity)]
#[worth(name = "yard.output", disclosed_with=Part, via=part, local_key=Ordinal)]
pub struct Output {
    pub gap: u64,

    pub part: worth_query_decl::EntityRef<Part>,
}

#[derive(worth_query_decl::WorthProducer)]
#[worth(name = "yard.emit", subject = Part, output = u64, emits(Output))]
pub struct Emit;

#[derive(WorthAction)]
#[worth(name = "yard.overwrite", writes(Output))]
pub struct Overwrite {}

worth_program! {
    pub struct Overlap;
    name: "yard.overlap",



    declare: [Part, Output, Emit, Overwrite],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn action_writes_to_producer_rows_are_refused_before_open() {
    let result =
        worth_query_open::HomeBuilder::<Overlap>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Emit>(|_, _, _| Ok(0))
            .open();
    let err = result.err().unwrap();
    assert!(
        format!("{err}").contains("an action cannot write a producer"),
        "{err:?}"
    );
}
