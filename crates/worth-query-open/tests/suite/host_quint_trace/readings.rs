//! Feed the actual election outcomes and branch counters to ReadingTrace.
use crate::suite::fixture::{
    answered, config, count_parts, principal, screened, unpacked, Cad, Count, Interlude, PartAudit,
    PartCount, EDITOR,
};
use crate::suite::one_job::{AskOnce, SaveOnce};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Barrier,
};
use worth_query_decl::Ability;
use worth_query_host::{Demanded, Error, Home, MAIN};
use worth_query_open::{MemoBudget, RamDisk, RamMedia};
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn reading_elections_saves_and_branch_lifetimes_match_the_model() {
    let budget = MemoBudget::entries(2.try_into().unwrap());
    let disk = RamDisk::new();
    let hold = Interlude::default();
    let refused = Arc::new(AtomicUsize::new(0));
    let open = || {
        let (cycle, saving) = (hold.clone(), hold.clone());
        let failures = refused.clone();
        let meet = Barrier::new(2);
        let calls = AtomicUsize::new(0);
        let builder = worth_query_open::HomeBuilder::<Cad>::new(
            RamMedia::new(&disk),
            config().memo_budget(budget),
        )
        .bind_recipe::<PartCount>(move |parts, asked| {
            if let Count::Constant(n @ (8 | 9)) = asked.count {
                // The waiter has to run the lost child's callback itself.
                if calls.fetch_add(1, Ordering::SeqCst) >= 2 {
                    return Err(Error::live_closed().into());
                }
                meet.wait();
                let other = Count::Constant(17 - n).into();
                let result = parts.ask::<PartCount>(&other);
                if matches!(result, Err(Demanded::Host(ref e)) if e.code() == "HOST_MEMO_CYCLE") {
                    failures.fetch_add(1, Ordering::SeqCst);
                    cycle.pause();
                    panic!("unwind leader");
                }
                return result.map(answered);
            }
            count_parts(parts, asked)
        })
        .bind_recipe::<PartAudit>(move |parts, asked| {
            let Count::Sum(of) = &asked.count else {
                panic!()
            };
            let children: Vec<_> = of.iter().map(unpacked).collect();
            let answers = parts.ask_each::<PartCount>(&children)?;
            saving.pause();
            Ok(answers.into_iter().map(answered).sum())
        });
        screened(builder)
            .provide(super::super::fixture::CadHooks::default())
            .open()
            .unwrap()
            .0
    };
    let home = open();
    let who = principal(&home, "editor", &[EDITOR, &[Ability::Delete]].concat());
    let editor = home.session(who).unwrap();
    let mut states = vec!["    {}".to_owned()];
    let mut record = |home: &Home<Cad>, op: &str, value: usize| {
        let stats = worth_query_ops::OpsHome::new(home)
            .diagnostics()
            .reading_stats();
        let (nodes, staged) = (stats.nodes, stats.staged);
        states.push(format!(
            r#"    {{ "op": "{op}", "value": {value}, "nodes": {nodes}, "staged": {staged} }}"#
        ));
    };
    let pin = editor.pin().unwrap();
    let (left, right) = hold.during(
        || {
            std::thread::scope(|scope| {
                let ask = |n| pin.once::<PartCount>(Count::Constant(n));
                let left = scope.spawn(move || ask(8));
                let right = scope.spawn(move || ask(9));
                (left.join(), right.join())
            })
        },
        || {
            // A cross-thread cycle is refused only after the first wait.
            record(
                &home,
                "wait",
                worth_query_ops::OpsHome::new(&home)
                    .memo_stats()
                    .unwrap()
                    .misses
                    .try_into()
                    .unwrap(),
            );
            record(&home, "refuse", refused.load(Ordering::SeqCst));
        },
    );
    let panic = match (left, right) {
        (Err(panic), Ok(Err(ref e))) | (Ok(Err(ref e)), Err(panic))
            if e.code() == "HOST_LIVE_CLOSED" =>
        {
            panic
        }
        other => panic!("expected a retry after the leader unwound: {other:?}"),
    };
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"unwind leader"));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .misses,
        3
    );
    record(
        &home,
        "unwind",
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .hits
            .try_into()
            .unwrap(),
    );
    drop(pin);
    let branch = editor.branches().create("scratch").unwrap();
    editor.branches().switch(branch).unwrap();
    let pin = editor.pin().unwrap();
    let children = |of: &[u64]| {
        let of: Vec<_> = of.iter().map(|&n| Count::Constant(n).into()).collect();
        Count::sum(&of).into()
    };
    let batch = children(&[7]);
    home.persist::<PartAudit>(&pin, &batch).unwrap();
    drop((pin, editor));
    home.close().unwrap();
    drop(home);
    disk.crash();

    // Asking the parent cold also validates its child. Either missing
    // slot forces a fresh callback even if the resident graph was correct.
    let home = open();
    let editor = home.session(who).unwrap();
    editor.branches().switch(branch).unwrap();
    let pin = editor.pin().unwrap();
    assert_eq!(
        crate::suite::one_job::taken(pin.with_job(|job| job.ask::<PartAudit>(&batch)).unwrap()),
        7
    );
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(stats.misses, 0);
    record(&home, "batch", stats.hits.try_into().unwrap());
    drop(pin);
    editor.branches().switch(MAIN).unwrap();
    editor.branches().delete("scratch").unwrap();
    record(
        &home,
        "drop",
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
    );
    let pin = editor.pin().unwrap();
    let outer = children(&[1, 2, 3]);
    hold.during(
        || home.persist::<PartAudit>(&pin, &outer).unwrap(),
        || {
            record(
                &home,
                "full",
                worth_query_ops::OpsHome::new(&home)
                    .diagnostics()
                    .reading_stats()
                    .staged,
            )
        },
    );
    let states = states.join(",\n");
    let produced = format!(
        r#"{{
  "vars": ["s", "result"],
  "states": [
{states}
  ]
}}
"#
    );
    super::same_as_committed(
        "readings.itf.json",
        include_str!("../../../../../proofs/quint/host/readings.itf.json"),
        &produced,
    );
}
