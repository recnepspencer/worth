//! A designer publishes under a case, borrowing read access to a supplier.
mod movements;
mod restoration;
use super::*;
use crate::suite::fixture::Ordinal;
use crate::suite::fixture::{Drawing, Held, Seen, EDITOR, OWNER, VIEWER};
use std::io::Read;
use worth_query_decl::{BlobField, WorthQuery};
use worth_query_host::{Pace, RowChange};

#[derive(WorthSchema)]
#[worth(entity = "yard.chunk", witnessed)]
pub struct Chunk {
    pub gap: u64,
    pub data: Option<BlobField<Drawing>>,
}

#[derive(WorthQuery)]
#[worth(query = "yard.chunks", from = Chunk, public, order_by(gap))]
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
    let mut upload = writer.blobs().writer()?;
    upload.push(&gap.to_le_bytes())?;
    let ticket = upload.commit()?;
    let [case, supplier, _] = w.parts;
    writer
        .act::<Edit, _>(Run::Fresh, case.id(), None, |d| {
            let row = d.insert_witnessed(
                b"field",
                Chunk { gap, data: None },
                &[supplier.id(), supplier.id()],
            )?;
            d.attach_blob(row, Chunk::DATA, ticket)?;
            Ok(row)
        })
        .and_then(Acted::executed)
        .map(|(id, _)| id)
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
    edit(&w.author, |d| d.set(w.parts[1], Part::GAP, gap));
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
        assert!(matches!(open, Err(Error::NotFound(row)) if row == id.id()));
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
        assert!(matches!(publish(&w, &writer, 7), Err(Error::NotFound(_))));
    }
    let case = w.parts[0].id();
    let act = |subject, id| {
        w.author
            .act::<Edit, _>(Run::Fresh, subject, None, |d| d.delete::<Chunk>(id))
    };
    assert!(w
        .author
        .act::<Edit, _>(Run::Fresh, case, None, |d| d
            .insert(Chunk { gap: 7, data: None }))
        .is_err());
    let id = publish(&w, &w.author, 7).unwrap();
    assert!(act(w.parts[1].id(), id).is_err());
    assert_eq!(bytes(&w.pin(), id).unwrap(), 7u64.to_le_bytes());
    act(case, id).unwrap();
    assert!(matches!(bytes(&w.pin(), id), Err(Error::NotFound(_))));
}

#[test]
fn a_supplier_can_delete_without_seeing_the_dependent() {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let writer = user(&w, "designer", EDITOR, VIEWER);
    let id = publish(&w, &writer, 7).unwrap();
    assert!(!supplier.pin().unwrap().exists(id).unwrap());
    assert!(w.pin().exists(id).unwrap());
    edit(&supplier, |d| d.delete(w.parts[1]));
    for reader in [&w.reader, &writer] {
        let pin = reader.pin().unwrap();
        assert!(!pin.exists(id).unwrap());
        assert!(matches!(bytes(&pin, id), Err(Error::NotFound(_))));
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
    use worth_query_host::{BranchProtection, PurposeId};

    let w = apart(false, &OWNERS);
    let source = branch(&w);
    let row = publish(&w, &w.author, 7).unwrap();
    edit(&w.author, |d| d.set(w.parts[2], Part::GAP, 21));
    w.author.branches().switch(MAIN).unwrap();
    let governance = w.home.governance();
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
        governance
            .revoke(target, governance.grant_id(label.as_bytes()))
            .unwrap();
        let review = branches.preview_merge(source, None).unwrap();
        assert_eq!(
            review.landed_of::<Chunk>().unwrap().is_empty(),
            scope != OWNERS[2]
        );
        assert!(matches!(
            branches.approve(review.proposal()),
            Err(Error::Authz(e)) if matches!(*e, worth_authz::Error::RowsOutOfReach {
                ability: Ability::Read, ..
            })
        ));
        grant(&w.home, (&label, who), VIEWER, target);
    }
    let review = branches.preview_merge(source, None).unwrap();
    assert_eq!(review.landed_of::<Chunk>().unwrap().len(), 1);
    let digest = Some(review.digest());
    assert!(matches!(
        main.merge_branch(source, None, digest, None),
        Err(Error::Authz(e)) if matches!(*e, worth_authz::Error::ApproverRequired { .. })
    ));
    assert_eq!(reviewer.pin().unwrap().commit(), before);
    let approval = branches.approve(review.proposal()).unwrap();
    main.merge_branch(source, None, digest, Some(&approval))
        .unwrap();
    let pin = reviewer.pin().unwrap();
    assert_eq!(bytes(&pin, row).unwrap(), 7u64.to_le_bytes());
    assert_eq!(pin.get(w.parts[2]).unwrap().unwrap().gap, 21);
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
            edit(&w.author, |d| d.delete(w.parts[1]));
        } else {
            edit(&w.author, |d| d.set(w.parts[2], Part::GAP, 21));
        }
        w.author
            .branches()
            .merge_branch(source, None, None, None)
            .unwrap();
        assert_eq!(w.pin().exists(id).unwrap(), !lost);
        w.home.checkpoint().unwrap();
        drop(w);
        disk.crash();
        let home = open(&disk, false);
        for who in [both, partial] {
            let pin = home.session(who).unwrap().pin().unwrap();
            if !lost && who == both {
                assert_eq!(bytes(&pin, id).unwrap(), 7u64.to_le_bytes());
            } else {
                assert!(matches!(bytes(&pin, id), Err(Error::NotFound(_))));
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

#[derive(WorthSchema)]
#[worth(entity = "yard.output", disclosed_with=Part, via=part, local_key=Ordinal)]
pub struct Output {
    pub gap: u64,

    pub part: worth_query_decl::EntityRef<Part>,
}

#[derive(WorthProducer)]
#[worth(producer = "yard.emit", evaluation = fresh, output = u64, reads(Part), required, emits(Output))]
pub struct Emit;

#[derive(WorthAction)]
#[worth(action = "yard.overwrite", writes(Output))]
pub struct Overwrite {}

worth_program! {
    pub struct Overlap;
    name: "yard.overlap",
    entities: [Part, Output],
    actions: [Overwrite],
    producers: [Emit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn action_writes_to_producer_rows_are_refused_before_open() {
    let result = Home::<Overlap>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Emit, Part>(|_, _, _| Ok(0))
        .open();
    let err = result.err().unwrap();
    assert!(
        format!("{err}").contains("an action cannot write a producer"),
        "{err:?}"
    );
}
