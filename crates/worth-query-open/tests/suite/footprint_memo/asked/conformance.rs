//! Real Home runs corresponding to the Lean vectors and Quint trace.
use super::{ask, bounded, entries, goods, principal, weigh, world, Quote, Quoting, Ran};
use super::{Answered, OWNER};
use crate::suite::one_job::SaveOnce;
use worth_query_open::RamDisk;

#[test]
fn ordered_cutoff_matches_the_proved_vectors() {
    use crate::suite::lean_vectors::{definition, numbers, vector};
    let lean = include_str!("../../../../../../proofs/lean/HostSoundness/ChildCutoff.lean");
    let reopen =
        include_str!("../../../../../../proofs/lean/composition/asked_answers/AskedAnswers.lean");
    let mut results = vec![];
    let mut cold = vec![];
    for (source, script) in [(lean, "edits"), (reopen, "reopenCases")] {
        for weight in numbers(definition(source, script)) {
            let ran = Ran::default();
            let disk = RamDisk::new();
            let home = ran.open(&disk, entries(32));
            let who = principal(&home, "editor", OWNER);
            let s = home.session(who).unwrap();
            let good = goods(&s, 1)[0];
            let asked = Quoting::Through(good, 2);
            let saved = home.persist::<Quote>(&s.pin().unwrap(), &asked);
            assert_eq!(saved.unwrap(), Answered(0));
            ran.take();
            if weight > 0 {
                weigh(&s, good, weight as i64);
            }
            drop(s);
            let reopened = script == "reopenCases";
            let home = if reopened {
                home.close().unwrap();
                drop(home);
                ran.open(&disk, entries(32))
            } else {
                home
            };
            let Answered(value) = ask(&home.session(who).unwrap(), &asked) else {
                panic!("unexpected decline")
            };
            if reopened {
                cold.push(value)
            } else {
                results.extend([ran.take().len() as u64, value]);
            }
        }
    }
    assert_eq!(results, numbers(vector(lean, "band_vector")));
    assert_eq!(cold, numbers(vector(reopen, "reopen_vector")));
}

#[test]
fn home_trace_matches_child_cutoff() {
    let (ran, home, s) = world(32);
    let good = goods(&s, 1)[0];
    let mut states = vec!["    {}".to_owned()];
    for op in ["cycle", "stop", "save", "save", "inside", "cross"] {
        match op {
            "inside" => weigh(&s, good, 7),
            "cross" => weigh(&s, good, 12),
            _ => {}
        }
        let whole = 1 << 20;
        let result = match op {
            "cycle" => bounded(&s, &Quoting::Round, whole).map(|(answer, _)| answer),
            "stop" => bounded(&s, &Quoting::DeafAfter(good), whole).map(|(answer, _)| answer),
            _ => home.persist::<Quote>(&s.pin().unwrap(), &Quoting::Through(good, 2)),
        };
        let refused = result.is_err();
        let value = match result {
            Ok(Answered(n)) => n as i64,
            Err(ref e) if op == "cycle" && e.code() == "HOST_MEMO_CYCLE" => -1,
            Err(e)
                if op == "stop"
                    && e.interruption() == Some(worth_query_host::Interruption::BudgetExceeded) =>
            {
                -1
            }
            other => panic!("unexpected result {other:?}"),
        };
        let runs = ran.take().len();
        let staged = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .staged;
        if refused {
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .memo_stats()
                    .unwrap()
                    .resident,
                0
            );
        }
        states.push(format!(r#"    {{ "op": "{op}", "runs": {runs}, "value": {value}, "staged": {staged}, "refused": {refused} }}"#));
    }
    let states = states.join(",\n");
    let produced = format!("{{\n  \"vars\": [\"s\"],\n  \"states\": [\n{states}\n  ]\n}}\n");
    crate::suite::host_quint_trace::same_as_committed(
        "child_cutoff.itf.json",
        include_str!("../../../../../../proofs/quint/host/child_cutoff.itf.json"),
        &produced,
    );
}
