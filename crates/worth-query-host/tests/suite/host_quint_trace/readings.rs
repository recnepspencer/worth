//! Feed the actual election outcomes and branch counters to ReadingTrace.
use crate::suite::fixture::{config, open_on, principal, PartAudit, PartCount, EDITOR};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_host::{Ability, Demanded, MemoBudget, RamDisk, RamMedia, Reading, MAIN};
use worth_signal::{Error, Joined, OnceFlightTable};

#[test]
fn reading_elections_saves_and_branch_lifetimes_match_the_model() {
    let budget = MemoBudget::entries(2.try_into().unwrap());
    let home = open_on(RamMedia::new(&RamDisk::new()), config().memo_budget(budget));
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
        editor
            .pin()
            .unwrap()
            .ask_once::<PartCount>(Reading::for_rows(b"interrupted", &[]), |_, _| {
                panic!("unwind leader")
            })
    }));
    assert!(failed.is_err());
    table.land(first, None);
    record("unwind", usize::from(waiter.wait().is_some()));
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
    home.persist::<PartAudit>(&pin, Reading::for_rows(b"released", &[]), |parent, _| {
        let child = Reading::for_rows(b"child", &[]);
        let answer = parent.produce::<PartCount>(child, |_, _| Ok(7));
        answer.map_err(Demanded::widen)
    })
    .unwrap();
    record("batch", saves.len());
    for save in saves {
        table.land(save, Some(1));
    }
    drop(pin);
    editor.branches().switch(MAIN).unwrap();
    editor.branches().delete("scratch").unwrap();
    record("drop", home.memo_stats().unwrap().resident);
    let pin = editor.pin().unwrap();
    home.persist::<PartAudit>(&pin, Reading::for_rows(b"outer", &[]), |parent, _| {
        for key in [b"child-a", b"child-b", b"child-c"] {
            let child = parent.produce::<PartCount>(Reading::for_rows(key, &[]), |_, _| Ok(3));
            child.map_err(Demanded::widen)?;
        }
        record("full", home.diagnostics().reading_stats().staged);
        Ok(9)
    })
    .unwrap();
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
