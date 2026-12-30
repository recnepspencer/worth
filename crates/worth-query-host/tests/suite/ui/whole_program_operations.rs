use worth_query_host::{ApprovalProposal, CommitId, Home, Session};

struct NotAProgram;

fn attempt(
    home: &Home<NotAProgram>,
    session: &Session<NotAProgram>,
    commit: CommitId,
    proposal: &ApprovalProposal,
) {
    let _ = home.close();
    let branches = session.branches();
    let _ = branches.cherry_pick(commit);
    let _ = branches.revert_commit(commit);
    let _ = branches.reapply_undone_merge(commit);
    let _ = branches.approve(proposal);
    let _ = branches.create("fork");
    let _ = session.governance();
    let _ = session.history();
}

fn main() {}
