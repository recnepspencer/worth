use worth_query_host::{ApprovalProposal, CommitId, Home, Session};
use worth_query_ops::{OpsSessionBranchesExt, OpsSessionExt};

mod parts;
use parts::{App, Model};

fn attempt(
    home: &Home<App>,
    session: &Session<App>,
    commit: CommitId,
    proposal: &ApprovalProposal,
) {
    let home = home.part::<Model>();
    let session = session.part::<Model>();
    let _ = home.close();
    let _ = home.behind::<App>();
    let _ = session.begin_gesture();
    let branches = session.branches();
    let _ = branches.cherry_pick(commit);
    let _ = branches.revert_commit(commit);
    let _ = branches.reapply_undone_merge(commit);
    let _ = branches.approve(proposal);
    let _ = branches.create("fork");
    let _ = session.add_member(session.principal(), session.principal());
    let _ = session.history().bookmarks();
}

fn main() {}
