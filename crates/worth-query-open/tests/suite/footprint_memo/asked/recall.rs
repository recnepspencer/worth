//! Recall through the public pin, with the installed recipe log as a witness.
use super::*;
use crate::suite::one_job::runs;
use worth_query_host::ReadHead;
use worth_query_ops::OpsHome;

fn counters(home: &Home<Tariff>) -> (u64, u64, usize, usize) {
    let ops = OpsHome::new(home);
    let memo = ops.memo_stats().unwrap();
    (
        memo.hits,
        memo.misses,
        memo.resident,
        ops.diagnostics().reading_stats().staged,
    )
}

fn miss(home: &Home<Tariff>, pin: &ReadHead<Tariff>, asked: &Quoting, ran: &Ran) {
    let before = counters(home);
    let result = runs::<_, Quote, _>(home, pin, || pin.cached_answer::<Quote>(asked).unwrap());
    assert_eq!(result, (None, 0));
    assert_eq!(ran.take(), NOTHING);
    assert_eq!(counters(home), before);
}

#[test]
fn a_cold_lookup_leaves_the_first_run_to_ask() {
    let (ran, home, s) = world(32);
    let asked = Quoting::Band(goods(&s, 1)[0], 3);
    miss(&home, &s.pin().unwrap(), &asked, &ran);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take(), [3]);
}

#[test]
fn a_warm_lookup_counts_one_hit_without_a_run() {
    let (ran, home, s) = world(32);
    let asked = Quoting::Band(goods(&s, 1)[0], 3);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take(), [3]);
    let (hits, misses, resident, staged) = counters(&home);
    assert_eq!(
        s.pin().unwrap().cached_answer::<Quote>(&asked).unwrap(),
        Some(Answered(0))
    );
    assert_eq!(ran.take(), NOTHING);
    assert_eq!(counters(&home), (hits + 1, misses, resident, staged));
}

#[test]
fn a_declared_refusal_is_a_hit() {
    let (ran, _home, s) = world(32);
    let good = goods(&s, 1)[0];
    weigh(&s, good, -9);
    let asked = Quoting::Band(good, 1);
    assert_eq!(ask(&s, &asked), BECAUSE_NINE);
    assert_eq!(ran.take(), [1]);
    assert_eq!(
        s.pin().unwrap().cached_answer::<Quote>(&asked).unwrap(),
        Some(BECAUSE_NINE)
    );
    assert_eq!(ran.take(), NOTHING);
}

#[test]
fn recall_matches_the_proved_child_edits() {
    use crate::suite::lean_vectors::{definition, numbers, vector};
    let lean = include_str!("../../../../../../proofs/lean/HostSoundness/ChildCutoff.lean");
    let mut hits = Vec::new();
    for weight in numbers(definition(lean, "recallCases")) {
        let (ran, _home, s) = world(32);
        let good = goods(&s, 1)[0];
        let asked = Quoting::Through(good, 2);
        assert_eq!(ask(&s, &asked), Answered(0));
        assert_eq!(ran.take(), [2, 1, 0]);
        act(&s, vec![TariffOp::SetNote { good, note: 7 }]);
        let recall = || s.pin().unwrap().cached_answer::<Quote>(&asked).unwrap();
        assert_eq!(recall(), Some(Answered(0)));
        if weight != 0 {
            weigh(&s, good, weight as i64);
        }
        hits.push(u64::from(recall().is_some()));
        assert_eq!(ran.take(), NOTHING);
    }
    assert_eq!(hits, numbers(vector(lean, "recall_vector")));
}

#[test]
fn an_evicted_child_needs_a_run_even_when_its_value_is_unchanged() {
    let (ran, home, s) = world(3);
    let ids = goods(&s, 2);
    let asked = Quoting::Through(ids[0], 2);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ask(&s, &Quoting::Band(ids[1], 9)), Answered(0));
    assert_eq!(ran.take(), [2, 1, 0, 9]);
    miss(&home, &s.pin().unwrap(), &asked, &ran);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take(), [0]);
}

#[test]
fn saved_answers_and_refusals_return_on_a_cold_reopen() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = ran.open(&disk, entries(32));
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let ids = goods(&s, 2);
    weigh(&s, ids[1], -9);
    let cases = [
        (Quoting::Through(ids[0], 1), Answered(0)),
        (Quoting::Through(ids[1], 1), BECAUSE_NINE),
    ];
    for (asked, expected) in &cases {
        assert_eq!(
            &home.persist::<Quote>(&s.pin().unwrap(), asked).unwrap(),
            expected
        );
    }
    assert_eq!(ran.take(), [1, 0, 1, 0]);
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = ran.open(&disk, entries(32));
    let pin = home.session(who).unwrap().pin().unwrap();
    assert_eq!(counters(&home).2, 0);
    for (asked, expected) in cases {
        assert_eq!(pin.cached_answer::<Quote>(&asked).unwrap(), Some(expected));
    }
    assert_eq!(ran.take(), NOTHING);
    assert!(counters(&home).2 > 0);
}

#[test]
fn a_later_miss_discards_the_first_childs_durable_hit() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = ran.open(&disk, entries(32));
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let ids = goods(&s, 2);
    let asked = Quoting::Chosen(ids[0], vec![ids[1]]);
    assert_eq!(
        home.persist::<Quote>(&s.pin().unwrap(), &asked).unwrap(),
        Answered(0)
    );
    assert_eq!(ran.take(), [1, 0, 0]);
    weigh(&s, ids[1], 12);
    drop(s);
    home.close().unwrap();
    drop(home);

    let home = ran.open(&disk, entries(32));
    let pin = home.session(who).unwrap().pin().unwrap();
    miss(&home, &pin, &asked, &ran);
    // The first child still stands and can be promoted on its own.
    let first = Quoting::Band(ids[0], 0);
    assert_eq!(
        pin.cached_answer::<Quote>(&first).unwrap(),
        Some(Answered(0))
    );
    assert_eq!(ran.take(), NOTHING);
}

#[test]
fn a_lookup_during_a_run_neither_waits_nor_disturbs_the_answer() {
    let (ran, _home, s) = world(32);
    let asked = Quoting::Band(goods(&s, 1)[0], 3);
    let pin = s.pin().unwrap();
    let answer = ran.hold.during(
        || pin.demand::<Quote>(&asked).unwrap(),
        || assert_eq!(pin.cached_answer::<Quote>(&asked).unwrap(), None),
    );
    assert_eq!(answer, Answered(0));
    assert_eq!(pin.cached_answer::<Quote>(&asked).unwrap(), Some(answer));
    assert_eq!(ran.take(), [3]);
}

#[test]
fn another_readers_saved_answer_is_invisible_even_with_equal_access() {
    let probe = |saved| {
        let disk = RamDisk::new();
        let ran = Ran::default();
        let home = ran.open(&disk, entries(32));
        let owner = principal(&home, "editor", OWNER);
        let peer = principal(&home, "peer", OWNER);
        let guest = entrant(&home, "guest");
        let s = home.session(owner).unwrap();
        let asked = Quoting::Band(goods(&s, 1)[0], 3);
        if saved {
            assert_eq!(
                home.persist::<Quote>(&s.pin().unwrap(), &asked).unwrap(),
                Answered(0)
            );
            assert_eq!(ran.take(), [3]);
        }
        drop(s);
        home.close().unwrap();
        drop(home);
        let home = ran.open(&disk, entries(32));
        let observations = [peer, guest].map(|who| {
            let pin = home.session(who).unwrap().pin().unwrap();
            miss(&home, &pin, &asked, &ran);
            let ops = OpsHome::new(&home);
            (ops.memo_stats().unwrap(), ops.diagnostics().reading_stats())
        });
        let pin = home.session(owner).unwrap().pin().unwrap();
        assert_eq!(
            pin.cached_answer::<Quote>(&asked).unwrap(),
            saved.then_some(Answered(0))
        );
        assert_eq!(ran.take(), NOTHING);
        observations
    };
    assert_eq!(probe(false), probe(true));
}

#[test]
fn ending_the_readers_grant_hides_their_own_warm_answer() {
    let (ran, home, s) = world(32);
    let asked = Quoting::Band(goods(&s, 1)[0], 3);
    let reader = entrant(&home, "reader");
    grant(&home, ("window", reader), OWNER, GrantTarget::Scope(SCOPE));
    let pin = home.session(reader).unwrap().pin().unwrap();
    assert_eq!(pin.demand::<Quote>(&asked).unwrap(), Answered(0));
    assert_eq!(
        pin.cached_answer::<Quote>(&asked).unwrap(),
        Some(Answered(0))
    );
    assert_eq!(ran.take(), [3]);
    let window = worth_query_host::grant_named(b"window");
    home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), window))
        .unwrap();
    miss(&home, &pin, &asked, &ran);
}

#[test]
fn historical_answers_that_form_a_cycle_cannot_be_recalled() {
    let (ran, home, s) = world(32);
    let ids = goods(&s, 2);
    let (a, b) = (ids[0], ids[1]);
    let first = Quoting::Ring(a, b);
    weigh(&s, a, 1);
    assert_eq!(ask(&s, &first), Answered(0));
    assert_eq!(ran.take(), [1, 1]);

    act(
        &s,
        vec![
            TariffOp::SetWeight { good: a, weight: 0 },
            TariffOp::SetWeight { good: b, weight: 1 },
        ],
    );
    assert_eq!(ask(&s, &Quoting::Ring(b, a)), Answered(0));
    assert_eq!(ran.take(), [1, 1]);

    // Each old parent still sees its own weight, but now each needs the other.
    weigh(&s, a, 1);
    let pin = s.pin().unwrap();
    miss(&home, &pin, &first, &ran);
    let error = pin.demand::<Quote>(&first).unwrap_err();
    assert_eq!(error.code(), "HOST_MEMO_CYCLE");
}
