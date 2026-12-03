//! Query obligations are owned by branch occurrences, including environment forks.
mod expired_fork;
pub(super) mod interrupted_original;
mod root_custody;
use super::program::{reviewable, EditStockAction};
use super::reviewing::{approve, digest, key, propose, proposed};
use super::*;
use worth_query_host::facade::application_entry::{
    WorthQueryApplicationRequestExt as _, WorthQueryOriginalOperation,
};
use worth_query_host::facade::branches::{CherryPickParent, MergeDenial};
use worth_query_host::facade::forks::{AuthContext, ForkDenial, ForkSpec};
use worth_query_host::facade::WorthQueryUserFacingRefusal as _;

fn edit_intent() -> EditStock {
    EditStock {
        sku: "bolt".to_owned(),
        by: 120,
        edit: Edit::Retitle("unexecuted".to_owned()),
    }
}

fn refused<T>(outcome: Result<T, BranchDenial>) {
    let denial = outcome
        .err()
        .expect("custody refuses while an obligation is open");
    assert!(matches!(
        denial,
        BranchDenial::Merge(MergeDenial::ObligationUnsettled)
    ));
    assert_eq!(
        denial.user_summary().code(),
        Some("query.execution.branch_merge.obligation_unsettled"),
    );
}

#[test]
fn an_invariant_refused_atomic_run_leaves_its_child_branch_discardable() {
    on_each_medium("refused-run-close", |room| {
        let branch = room.cut(room.main(), "refused");
        let before = room.revision(branch);
        let writer = room.session().on_branch(branch);
        let denial = writer
            .run(EditStock {
                edit: Edit::Receive(-1_000),
                ..edit_intent()
            })
            .err()
            .expect("the invariant refuses the atomic run");
        assert_eq!(
            denial.domain_refusal().expect("the domain rule ran").code(),
            "stock.negative",
        );
        assert_eq!(room.revision(branch), before);
        let session = room.session();
        let branches = session.branches();
        if room.path.is_some() {
            assert!(
                branches.has_open_obligations(branch).unwrap(),
                "the Directory run left its original retention staged"
            );
        }
        branches
            .delete_branch(&named("refused"))
            .expect("a released run leaves no open branch custody");
    });
}

#[test]
fn a_reopened_original_blocks_only_its_occurrence_until_withdrawn() {
    let room = Stockroom::open(Some(home_path("obligation-reopen")), 0);
    let [held, clear] = ["held", "clear"].map(|name| room.cut(room.main(), name));
    room.edit(held, "bolt", Edit::Receive(5));
    room.edit(clear, "nut", Edit::Receive(4));
    let before = room.on_hand(room.main(), "bolt");
    let identity = {
        let writer = room.session().on_branch(held);
        let scope = writer.fresh_scope();
        let request = writer.request(&scope);
        let desc = request
            .mutate(edit_intent())
            .without_source()
            .idempotency_owned(120)
            .map_err(|(_, _, cause)| cause)
            .unwrap();
        let operation = desc
            .retain_durable_operation::<StockProgram, EditStockAction>(
                &request,
                room.home.runtime(),
            )
            .map_err(|(_, cause)| cause)
            .unwrap();
        operation
            .handoff_for_reopen(&request)
            .map_err(|(_, cause)| cause)
            .unwrap()
            .0
            .identity()
    };

    let room = room.reopened();
    let [held, clear] = ["held", "clear"].map(|name| room.branch(name));
    let main = room.main();
    let session = room.session();
    let branches = session.branches();
    assert!(branches.has_open_obligations(held).unwrap());
    assert!(!branches.has_open_obligations(main).unwrap());
    assert!(!branches.has_open_obligations(clear).unwrap());
    refused(branches.preview_merge(main, held));
    refused(branches.preview_merge(held, main));
    assert!(matches!(
        branches.delete_branch(&named("held")),
        Err(BranchDenial::Close(cause)) if matches!(
            *cause,
            worth_query_host::facade::product::WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled
        ),
    ));

    room.merged(main, clear);
    assert_eq!(room.on_hand(main, "bolt"), before);
    assert!(branches.has_open_obligations(held).unwrap());

    let bounds = worth_foundational::facade::ValueDecodeBounds::new(16384, 2048, 256, 64);
    let scope = session.fresh_scope();
    let found =
        WorthQueryOriginalOperation::readmit_native::<_, EditStock, StockProgram, EditStockAction>(
            identity,
            &session.request(&scope),
            room.home.runtime(),
            bounds,
        );
    assert!(
        found.is_err(),
        "the recorded identity does not open on main"
    );
    let writer = room.session().on_branch(held);
    let request = writer.request(&scope);
    let original = WorthQueryOriginalOperation::readmit_native::<
        _,
        EditStock,
        StockProgram,
        EditStockAction,
    >(identity, &request, room.home.runtime(), bounds)
    .unwrap();
    original
        .close_unexecuted(&request)
        .map_err(|(_, cause)| cause)
        .unwrap();
    assert!(!branches.has_open_obligations(held).unwrap());
    room.merged(main, held);
    assert_eq!(room.on_hand(main, "bolt"), before + 5);
    branches.delete_branch(&named("held")).unwrap();
    assert!(!branches
        .has_open_obligations(room.cut(main, "held"))
        .unwrap());
}

#[test]
fn an_obligation_opened_after_review_refuses_both_landing_paths() {
    let room = Stockroom::open(Some(home_path("obligation-review")), 0);
    let main = room.main();
    let source = room.cut(main, "source");
    room.edit(source, "bolt", Edit::Receive(3));
    room.edit(main, "nut", Edit::Receive(2));
    let session = room.session();
    let branches = session.branches();
    let at = room.revision(main);
    let proposal = proposed(propose(&room, main, source, "before-retaining"));
    let packet = digest(&room, &proposal);
    let preview = room.preview(main, source).unwrap();
    let PreviewOutcome::Preview(preview) = preview else {
        panic!("the source changed");
    };
    let review = preview.review().unwrap();
    let counsel = room.session_of("counsel");
    let scoped = || {
        counsel.branches().preview_merge_within(
            &reviewable(),
            &RefSpec::Head(main),
            &RefSpec::Head(source),
        )
    };
    let before = scoped().expect("counsel has the declared scope");
    let writer = room.session().on_branch(source);
    let scope = writer.fresh_scope();
    let request = writer.request(&scope);
    let desc = request
        .mutate(edit_intent())
        .without_source()
        .idempotency_owned(120)
        .map_err(|(_, _, cause)| cause)
        .unwrap();
    let operation = desc
        .retain_durable_operation::<StockProgram, EditStockAction>(&request, room.home.runtime())
        .map_err(|(_, cause)| cause)
        .unwrap();
    refused(branches.propose_merge(main, at, source, key("while-retained")));
    refused(branches.merge(main, source, review));
    refused(approve(&room, &proposal, packet, at, "approve-retained"));
    refused(branches.cherry_pick(
        main,
        at,
        &RefSpec::Head(source),
        CherryPickParent::Single,
        Default::default(),
    ));
    let source_at = room.revision(source);
    refused(branches.revert_commit(
        source,
        source_at,
        &RefSpec::Head(source),
        CherryPickParent::Single,
    ));
    assert_eq!(room.revision(main), at);
    assert_eq!(room.revision(source), source_at);

    let after = scoped().expect("the hidden obligation does not change disclosure");
    assert!(matches!(&before, PreviewOutcome::Preview(_)));
    assert_eq!(format!("{before:?}"), format!("{after:?}"));
    operation
        .close_unexecuted(&request)
        .map_err(|(_, cause)| cause)
        .unwrap();
    assert_eq!(
        approve(&room, &proposal, packet, at, "approve-retained")
            .unwrap()
            .get(),
        at.get() + 1
    );
}

#[test]
fn an_obligation_in_one_sandbox_refuses_its_promotion_and_discard() {
    let room = Stockroom::open(Some(home_path("obligation-sandbox")), 0);
    let home_session = room.session();
    let main = home_session.branch();
    let branches = home_session.branches();
    let scope = home_session.fresh_scope();
    let owner = program::principal(&room.home, &room.clock, "owner");
    let auth = AuthContext::new(&owner, &scope);
    let fork = branches
        .fork_environment(ForkSpec::sandbox("held-fork"))
        .unwrap();
    let sibling = branches
        .fork_environment(ForkSpec::sandbox("clear-fork"))
        .unwrap();

    let (operation, promotion, at) = {
        let inside = fork.session(&owner, &scope).unwrap();
        let request = inside.request(&scope);
        let desc = request
            .mutate(edit_intent())
            .without_source()
            .idempotency_owned(120)
            .map_err(|(_, _, cause)| cause)
            .unwrap();
        let operation = desc
            .retain_durable_operation::<StockProgram, EditStockAction>(
                &request,
                room.home.runtime(),
            )
            .map_err(|(_, cause)| cause)
            .unwrap();
        let counsel = program::principal(&room.home, &room.clock, "counsel");
        let scoped_reader = fork.session(&counsel, &scope).unwrap();
        assert!(matches!(
            scoped_reader.has_open_obligations(),
            Err(ForkDenial::Origin(BranchDenial::AbilityDenied(_)))
        ));
        assert!(inside.has_open_obligations().unwrap());
        assert!(!sibling
            .session(&owner, &scope)
            .unwrap()
            .has_open_obligations()
            .unwrap());
        assert!(!branches.has_open_obligations(main).unwrap());

        let at = room.revision(main);
        let promotion = branches.allocate_promotion_key(&fork, main, at).unwrap();
        refused(branches.promote_from_fork(&fork, main, at, promotion));
        assert_eq!(room.revision(main), at);
        (operation, promotion, at)
    };
    let fork = match fork.discard(&auth) {
        Err((fork, worth_query_host::facade::forks::ForkDenial::BranchClose(
            worth_query_host::facade::product::WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled
        ))) => fork,
        _ => panic!("discard leaves the unsettled fork available to its original owner"),
    };
    {
        let inside = fork.session(&owner, &scope).unwrap();
        let request = inside.request(&scope);
        operation
            .close_unexecuted(&request)
            .map_err(|(_, cause)| cause)
            .unwrap();
        assert!(!inside.has_open_obligations().unwrap());
        branches
            .promote_from_fork(&fork, main, at, promotion)
            .unwrap();
    }
    fork.discard(&auth).map_err(|(_, cause)| cause).unwrap();
    sibling.discard(&auth).map_err(|(_, cause)| cause).unwrap();
}
