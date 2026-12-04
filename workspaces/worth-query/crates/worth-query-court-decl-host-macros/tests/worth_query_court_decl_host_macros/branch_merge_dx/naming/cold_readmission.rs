//! Cold owner readmission after retired fork and review churn.
use std::path::{Path, PathBuf};

use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::branches::{
    BranchName, BranchRequestKey, ProductRevision, ProposeOutcome,
};
use worth_query_host::facade::forks::{AuthContext, ForkSpec};
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use super::actions::Change;
use super::archive_meter::{ReadMeter, SetMeter};
use super::reconciliation::{at, birth, cut, edit, part};
use super::*;

type Home = WorthQueryApplicationHome<PartSchema, PartProgram>;

fn close(home: Home) {
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap_or_else(|_| panic!("the court's Directory Home closes"));
}

pub(crate) fn prepared(
    label: &str,
    churn: usize,
    clock: &WorthQueryAdmissionClock,
) -> (PathBuf, ProductRevision) {
    let path = super::super::home_path(label);
    let home = open(Some(&path), clock);
    let owner = authenticated(&home, clock);
    let agent = home.session(owner.clone());
    let main = agent.branch();
    agent
        .run(SetMeter {
            value: 1,
            initialize: true,
        })
        .unwrap();
    birth(&agent, main, "anchor", "anchor");
    birth(&agent, main, "member", "member");
    for _ in 0..12 {
        edit(
            &agent,
            main,
            "anchor",
            Change::GroupWith("member".to_owned()),
        );
        edit(&agent, main, "anchor", Change::DissolveGroup);
    }
    edit(
        &agent,
        main,
        "anchor",
        Change::GroupWith("member".to_owned()),
    );
    edit(&agent, main, "member", Change::Amend(1));
    let historical = at(&agent, main);
    for value in 2..=64 {
        edit(&agent, main, "member", Change::Amend(value));
    }
    let branches = agent.branches();
    let side = cut(&agent, main, "retiring");
    edit(&agent, side, "member", Change::Amend(71));
    for each in 0..churn {
        let key = BranchRequestKey::new(&format!("declined-{each}")).unwrap();
        let ProposeOutcome::Proposed(review) = branches
            .propose_merge(main, at(&agent, main), side, key)
            .unwrap()
        else {
            panic!("the review must be proposed");
        };
        review.cancel(&agent).map_err(|(_, cause)| cause).unwrap();
    }
    branches
        .delete_branch(&BranchName::new("retiring").unwrap())
        .unwrap();
    let scope = agent.fresh_scope();
    let auth = AuthContext::new(&owner, &scope);
    for _ in 0..churn {
        branches
            .fork_environment(ForkSpec::sandbox("retiring-fork"))
            .unwrap()
            .discard(&auth)
            .map_err(|(_, cause)| cause)
            .unwrap();
    }
    drop(agent);
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    home.checkpoint(&ExecutionRequest::serial(&serial)).unwrap();
    close(home);
    (path, historical)
}

/// A scalar change exported from a fork of the prepared naming Home.
pub(crate) fn archive_round_trip(path: &Path, clock: &WorthQueryAdmissionClock) {
    let origin = super::super::archive_transport::SavedDirectory::save(path);
    let source = open(Some(path), clock);
    let agent = source.session(authenticated(&source, clock));
    let main = agent.branch();
    let side = cut(&agent, main, "offline");
    agent
        .clone()
        .on_branch(side)
        .run(SetMeter {
            value: 97,
            initialize: false,
        })
        .unwrap();
    let branches = agent.branches();
    let ProposeOutcome::Proposed(review) = branches
        .propose_merge(
            main,
            at(&agent, main),
            side,
            BranchRequestKey::new("archive").unwrap(),
        )
        .unwrap()
    else {
        panic!("a scalar-only review is portable");
    };
    let archive = branches.export_review_archive(review.id()).unwrap();
    drop(agent);
    close(source);

    let path = origin.restore();
    let target = open(Some(&path), clock);
    let agent = target.session(authenticated(&target, clock));
    let main = agent.branch();
    let branches = agent.branches();
    let proposal = branches
        .import_review_archive(archive.bytes(), archive.digest())
        .unwrap();
    let packet = branches.review_packet(proposal.id()).unwrap();
    branches
        .approve_merge(
            main,
            &proposal,
            packet.digest(),
            at(&agent, main),
            BranchRequestKey::new("approve").unwrap(),
        )
        .unwrap();
    assert_eq!(agent.query(ReadMeter { meter_id: 1 }).unwrap()[0].level, 97);
    drop(agent);
    close(target);
}

/// Consumes the reopened fixture only after checking the imported scalar and
/// the group identity expected at its current head.
pub(crate) fn observe_reopened(home: Home, clock: &WorthQueryAdmissionClock) {
    let agent = home.session(authenticated(&home, clock));
    let member = part(&agent, agent.branch(), "member").unwrap().remove(0);
    assert_eq!(member.value, 64);
    assert_eq!(agent.query(ReadMeter { meter_id: 1 }).unwrap()[0].level, 97);
    assert!(member.assembly.is_some());
    drop(agent);
    close(home);
}

/// Select an older revision from the persisted World navigation index.
pub(crate) fn observe_historical(
    path: &Path,
    clock: &WorthQueryAdmissionClock,
    revision: ProductRevision,
) {
    let home = open(Some(path), clock);
    let agent = home.session(authenticated(&home, clock));
    let branch = agent
        .branches()
        .create_branch(
            agent.branch(),
            &BranchName::new("restored-history").unwrap(),
            revision,
        )
        .unwrap()
        .branch();
    assert_eq!(part(&agent, branch, "member").unwrap()[0].value, 1);
    drop(agent);
    close(home);
}
