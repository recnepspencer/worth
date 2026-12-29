//! Map the two WAL barriers and the independently visible reader root.
//! The action nonce is observed by attempting its normal second spend.
use super::super::fixture::unbounded_work;
use super::super::quint_traces::{int, itf, same_as_committed, string};
use super::*;

#[test]
fn submitted_synced_and_visible_are_separate_observations() {
    let (w, media, gate) = gated(Gated::WalSync);
    let p = w.plan(1);
    let digest = p.proposal().digest();
    let first = w.home.branch(MAIN).unwrap();
    let second = w.home.branch(w.source).unwrap();
    let mut states = vec![];
    let mut votes = 0;
    let mut observe = |op: &str, votes: i64, pending: i64, durable: i64| {
        let live = w.home.branch(MAIN).unwrap();
        let source = w.home.branch(w.source).unwrap();
        let view = w.home.view(MAIN, WHO, None).unwrap();
        let ordinal = |id| {
            assert_eq!(id, live.head);
            int(i64::from(id != first.head))
        };
        let amount = |aspect| {
            let row = view.get(w.row, aspect).unwrap().unwrap();
            let Some(Value::Int(x)) = row.fields()[0].value() else {
                panic!("int")
            };
            int(*x)
        };
        let meta = view.commit_meta().unwrap();
        let parents = meta.as_ref().map_or(0, |m| {
            assert_eq!(m.actor.value(), Some(&Value::Entity(WHO)));
            assert_eq!(m.signed, Some(digest.to_bytes()));
            assert_eq!(m.parents, [first.head, second.head]);
            assert_eq!(m.approvers.len(), 2);
            m.parents.len() as i64
        });
        let pin = w
            .home
            .home_records()
            .unwrap()
            .named_branch("verified")
            .unwrap();
        let result = w.home.signed_status(MAIN, WHO, [1; 32], digest).unwrap();
        let busy = matches!(result, SignedLookup::Busy);
        let receipt = match result {
            SignedLookup::Published(a, id, _) => {
                assert_eq!(a.subject, w.row);
                ordinal(id)
            }
            SignedLookup::Busy | SignedLookup::Available(()) => int(0),
            _ => panic!("unexpected key decision"),
        };
        states.push(vec![
            ("op", string(op)),
            ("votes", int(votes)),
            ("busy", busy.to_string()),
            ("pending", int(pending)),
            ("durable", int(durable)),
            ("commit", ordinal(live.head)),
            (
                "gen",
                int((live.movement_generation - first.movement_generation) as i64),
            ),
            (
                "source",
                int((source.movement_generation - second.movement_generation) as i64),
            ),
            ("parents", int(parents)),
            ("sibling", amount(LABEL)),
            ("signed", amount(NOTE)),
            ("receipt", receipt),
            (
                "pin",
                pin.map_or(int(0), |b| ordinal(w.home.branch(b).unwrap().head)),
            ),
            ("tag", view.branch_tag(7).unwrap().map_or(int(0), ordinal)),
            (
                "freeze",
                source
                    .sharing
                    .protection()
                    .forbids_direct_writes()
                    .to_string(),
            ),
        ]);
    };
    observe("start", votes, 0, 0);
    for who in [85, 86] {
        w.home
            .record_approval(principal(who), p.proposal())
            .unwrap();
        votes = w
            .home
            .branch_readiness(p.proposal(), WHO.into(), &unbounded_work())
            .unwrap()
            .approvals[0]
            .1
            .approvers
            .len() as i64;
        observe("vote", votes, 0, 0);
    }
    let SignedLookup::Available(claim) = w.claim(1, &p) else {
        panic!("claim")
    };
    observe("first", votes, 0, 0);
    let stage = p
        .prepare(&w.home, claim, None, |_| Ok::<_, Error>(None))
        .unwrap();
    observe("prepare", votes, 0, 0);
    gate.arm();
    media.synced.arm();
    std::thread::scope(|s| {
        let job = s.spawn(|| w.publish(stage));
        gate.await_parked();
        observe("submit", votes, 1, 0);
        gate.release();
        media.synced.await_parked();
        observe("durable", votes, 0, 1);
        media.synced.release();
        job.join().unwrap().unwrap();
    });
    observe("install", votes, 0, 1);
    observe("query", votes, 0, 1);
    let mut tx = w.home.begin(MAIN, Some(WHO.into())).unwrap();
    assert!(matches!(
        tx.record_branch_action(w.source, digest.to_bytes(), vec![]),
        Err(Error::ActionPlanSpent)
    ));
    same_as_committed(
        "relational/signed_merge.itf.json",
        include_str!("../../../../../proofs/quint/relational/signed_merge.itf.json"),
        &itf(&states),
    );
}
