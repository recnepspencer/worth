use worth_store::{ClusterLeaderToken, QuorumCommitted};

fn duplicate(token: ClusterLeaderToken, committed: QuorumCommitted) {
    let _ = token.clone();
    let _ = committed.clone();
}

fn main() {
    let _ = worth_relational::lifecycle::LeaderAdmission {};
    let _ = ClusterLeaderToken {};
    let _ = QuorumCommitted {};
}
