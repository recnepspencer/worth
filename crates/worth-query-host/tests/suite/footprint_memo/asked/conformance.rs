//! Real Home runs corresponding to the Lean vectors and Quint trace.
use super::{
    edit, open, parts, price, principal, runs, Answered, Log, PartCount, Price, CYCLE,
    STOP_AFTER_CHILD,
};
use crate::suite::fixture::{budget, OWNER};
use worth_query_host::{CancellationSource, Error, ExecutionStop, RamDisk, Stop};

#[test]
fn ordered_cutoff_matches_the_proved_vectors() {
    use crate::suite::lean_vectors::{definition, numbers, vector};
    let lean = include_str!("../../../../../../proofs/lean/HostSoundness/ChildCutoff.lean");
    let reopen =
        include_str!("../../../../../../proofs/lean/composition/asked_answers/AskedAnswers.lean");
    let mut results = vec![];
    let mut cold = vec![];
    for (source, script) in [(lean, "edits"), (reopen, "reopenCases")] {
        for x in numbers(definition(source, script)) {
            let log = Log::default();
            let disk = RamDisk::new();
            let home = open(&disk, &log, 32);
            let who = principal(&home, "editor", OWNER);
            let s = home.session(who).unwrap();
            let row = parts(&s, 1)[0];
            let q = price(row, 2);
            assert_eq!(
                home.ask_persisted::<PartCount>(&s.pin().unwrap(), q.clone())
                    .unwrap(),
                Answered(0)
            );
            runs(&log);
            if x > 0 {
                edit(&s, row, x as i64);
            }
            drop(s);
            let reopened = script == "reopenCases";
            let home = if reopened {
                home.close().unwrap();
                drop(home);
                open(&disk, &log, 32)
            } else {
                home
            };
            let pin = home.session(who).unwrap().pin().unwrap();
            let Answered(value) = pin.ask::<PartCount>(q).unwrap() else {
                panic!("unexpected decline")
            };
            if reopened {
                cold.push(value)
            } else {
                results.extend([runs(&log).len() as u64, value]);
            }
        }
    }
    assert_eq!(results, numbers(vector(lean, "band_vector")));
    assert_eq!(cold, numbers(vector(reopen, "reopen_vector")));
}

#[test]
fn home_trace_matches_child_cutoff() {
    let log = Log::default();
    let home = open(&RamDisk::new(), &log, 32);
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let row = parts(&s, 1)[0];
    let mut states = vec!["    {}".to_owned()];
    for op in ["cycle", "stop", "save", "save", "inside", "cross"] {
        match op {
            "inside" => edit(&s, row, 7),
            "cross" => edit(&s, row, 12),
            _ => {}
        }
        let pin = s.pin().unwrap();
        let result = match op {
            "cycle" => pin.ask::<PartCount>(Price {
                mode: CYCLE,
                ..price(row, 0)
            }),
            "stop" => pin
                .compute_job(budget(2, 1 << 20), CancellationSource::new().token())
                .unwrap()
                .run(|job| {
                    job.ask::<PartCount>(Price {
                        mode: STOP_AFTER_CHILD,
                        ..price(row, 1)
                    })
                })
                .map(|(answer, _)| answer),
            _ => home.ask_persisted::<PartCount>(&pin, price(row, 2)),
        };
        let refused = result.is_err();
        let value = match result {
            Ok(Answered(n)) => n as i64,
            Err(Error::CyclicProducerDependency) if op == "cycle" => -1,
            Err(e)
                if op == "stop"
                    && e.interruption() == Some(Stop::Execution(ExecutionStop::BudgetExceeded)) =>
            {
                -1
            }
            other => panic!("unexpected result {other:?}"),
        };
        let runs = runs(&log).len();
        let staged = home.diagnostics().reading_stats().staged;
        if refused {
            assert_eq!(home.memo_stats().unwrap().resident, 0);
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
