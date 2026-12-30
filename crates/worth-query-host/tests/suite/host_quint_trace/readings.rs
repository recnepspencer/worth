//! Feed the actual election outcomes and branch counters to ReadingTrace.
use crate::suite::fixture::{
    audit_parts, config, count_parts, principal, screened, Cad, Count, Interlude, PartAudit,
    PartCount, EDITOR,
};
use crate::suite::one_job::{AskOnce, SaveOnce};
use worth_query_host::{Ability, Home, MemoBudget, RamDisk, RamMedia, MAIN};
use worth_signal::{Error, Joined, OnceFlightTable};

#[test]
fn reading_elections_saves_and_branch_lifetimes_match_the_model() {
    let budget = MemoBudget::entries(2.try_into().unwrap());
    let (interrupted, hold) = (Count::Constant(0), Interlude::default());
    let (unwinds, holds) = (interrupted.clone(), hold.clone());
    let media = RamMedia::new(&RamDisk::new());
    let home = Home::<Cad>::builder(media, config().memo_budget(budget))
        .recipe::<PartCount>(move |parts, asked| match asked.count == unwinds {
            true => panic!("unwind leader"),
            false => count_parts(parts, asked),
        })
        .recipe::<PartAudit>(move |parts, asked| {
            let sum = audit_parts(parts, asked)?;
            holds.pause();
            Ok(sum)
        });
    let home = screened(home).open().unwrap().0;
    let who = principal(&home, "editor", &[EDITOR, &[Ability::Delete]].concat());
    let editor = home.session(who).unwrap();
    let mut states = vec!["    {}".to_owned()];
    let mut record = |op: &str, value: usize| {
        let stats = home.diagnostics().reading_stats();
        let (nodes, staged) = (stats.nodes, stats.staged);
        states.push(format!(
            r#"    {{ "op": "{op}", "value": {value}, "nodes": {nodes}, "staged": {staged} }}"#
        ));
    };
    let mut table = OnceFlightTable::<&str, usize, u32>::new();
    let Joined::Lead(first) = table.join(&"produce", 1).unwrap() else {
        panic!()
    };
    let Joined::Lead(other) = table.join(&"other", 2).unwrap() else {
        panic!()
    };
    let Joined::Wait(waiter) = table.join(&"produce", 2).unwrap() else {
        panic!()
    };
    record("wait", 2);
    record(
        "refuse",
        usize::from(matches!(table.join(&"other", 1), Err(Error::WaitCycle))),
    );
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        editor.pin().unwrap().once::<PartCount>(interrupted)
    }));
    assert!(failed.is_err());
    table.land(first, None);
    let outcome = waiter
        .wait_cancellable(&worth_exec::uncancellable_token(), || {})
        .unwrap();
    record("unwind", usize::from(outcome.is_some()));
    table.land(other, None);
    let branch = editor.branches().create("scratch").unwrap();
    editor.branches().switch(branch).unwrap();
    let pin = editor.pin().unwrap();
    let mut saves = Vec::new();
    for key in ["save-a", "save-b"] {
        let Joined::Lead(save) = table.join(&key, 1).unwrap() else {
            panic!()
        };
        saves.push(save);
    }
    let children = |of: &[u64]| {
        let of: Vec<_> = of.iter().map(|&n| Count::Constant(n).into()).collect();
        Count::sum(&of).into()
    };
    home.persist::<PartAudit>(&pin, &children(&[7])).unwrap();
    record("batch", saves.len());
    for save in saves {
        table.land(save, Some(1));
    }
    drop(pin);
    editor.branches().switch(MAIN).unwrap();
    editor.branches().delete("scratch").unwrap();
    record("drop", home.memo_stats().unwrap().resident);
    let pin = editor.pin().unwrap();
    let outer = children(&[1, 2, 3]);
    hold.during(
        || home.persist::<PartAudit>(&pin, &outer).unwrap(),
        || record("full", home.diagnostics().reading_stats().staged),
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
