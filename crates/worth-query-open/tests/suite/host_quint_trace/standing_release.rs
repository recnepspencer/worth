use super::{op, same_as_committed, Trace};
use crate::suite::fixture::datums::*;
use worth_query_host::{Session, MAIN};
use worth_query_open::RamDisk;
use worth_query_ops::OpsReadExt;

#[test]
fn ten_unrelated_commits_and_cold_reopen_leave_the_first_break_in_scope() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, w) = drawing(&home);
    let actor = s.principal();
    let mut trace = Trace::new();
    let observe = |session: &Session<Picks>| {
        i64::try_from(
            session
                .pin()
                .unwrap()
                .broken_references::<Resolve, _>(w.model)
                .unwrap()
                .len(),
        )
        .unwrap()
    };
    w.split(&s);
    trace.push(op("split", 0, (0, 0, 0)), ("ok", observe(&s), 0));
    for i in 1..=10 {
        edit(
            &s,
            crate::suite::fixture::datums::SetModelRevision {
                model: w.model,
                revision: i,
            },
        )
        .unwrap();
        trace.push(op("unrelated", 0, (0, 0, 0)), ("ok", observe(&s), 0));
    }
    drop(s);
    home.close().unwrap();
    drop(home);
    let recovered = open(&disk);
    let s = recovered.session(actor).unwrap();
    s.branches().switch(w.branch).unwrap();
    let broken = observe(&s);
    trace.push(op("restart", 0, (0, 0, 0)), ("ok", broken, 0));
    s.branches().switch(MAIN).unwrap();
    let head = s.pin().unwrap().commit();
    let refused = s.branches().merge_branch(w.branch, None, None).unwrap_err();
    assert_eq!(refused.spec().gate_subject, Some(w.datum.id()));
    assert_eq!(refused.spec().gate_reason, Some("broken_reference"));
    assert_eq!(s.pin().unwrap().commit(), head);
    trace.push(
        op("fastForward", 0, (0, 0, 0)),
        (refused.spec().gate_reason.unwrap(), broken, 0),
    );
    same_as_committed(
        "standing_release.itf.json",
        include_str!("../../../../../proofs/quint/host/standing_release.itf.json"),
        &trace.render(),
    );
}
