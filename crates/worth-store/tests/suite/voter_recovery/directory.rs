use super::*;
use worth_store::MediaOp;

#[test]
fn directory_exit_after_vote_flush_cannot_supply_a_rival_vote() {
    use crate::{Landing, ScriptedMedia};
    use std::sync::atomic::{AtomicU64, Ordering};
    use worth_store::FsMedia;
    const CHILD: &str = "WORTH_VOTER_EXIT";
    let site = |path: &std::path::Path, create: bool| {
        let media = FsMedia::open(path.with_extension("custody")).unwrap();
        let witness = if create {
            VoterWitness::enroll(media, SEEDS[1])
        } else {
            VoterWitness::open(media)
        };
        witness
            .unwrap()
            .bind(ClusterConfig::new(genesis(), B).unwrap())
            .unwrap()
    };
    if let Some(dir) = std::env::var_os(CHILD) {
        let count = AtomicU64::new(0);
        let media =
            ScriptedMedia::new(FsMedia::open(&dir).unwrap()).with_hook(move |op, name, at| {
                if op == MediaOp::AtomicReplace
                    && name == "manifest"
                    && at == Landing::After
                    && count.fetch_add(1, Ordering::Relaxed) == 2
                {
                    std::process::exit(43);
                }
                Ok(())
            });
        let mut b =
            ClusterStore::open(media, settings(), site(std::path::Path::new(&dir), false)).unwrap();
        let _ = b.vote(A, node(A).campaign().unwrap());
        panic!("vote did not reach the flush");
    }
    let path = crate::scratch_dir("durable-vote").join("data");
    drop(
        ClusterStore::provision(FsMedia::open(&path).unwrap(), settings(), site(&path, true))
            .unwrap(),
    );
    let status=std::process::Command::new(std::env::current_exe().unwrap()).args([
        "--exact","suite::voter_recovery::directory::directory_exit_after_vote_flush_cannot_supply_a_rival_vote"
    ]).env(CHILD,&path).status().unwrap();
    assert_eq!(status.code(), Some(43));
    let mut b = ClusterStore::open(
        FsMedia::open(&path).unwrap(),
        settings(),
        site(&path, false),
    )
    .unwrap();
    assert_eq!(b.status().unwrap().voted_for, Some(A));
    assert!(!b.vote(C, node(C).campaign().unwrap()).unwrap().granted());
}
