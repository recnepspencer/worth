use super::*;

#[derive(Default)]
struct Trace {
    states: Vec<String>,
    vector: Vec<i64>,
}

impl Trace {
    fn record(&mut self, op: i64, values: [i64; 3], waves: usize, refused: bool) {
        let [left, right, result] = values;
        if waves > 0 {
            self.vector.extend([left, right, waves as i64, result]);
        }
        let fields = ["op", "left", "right", "waves", "result", "refused"]
            .into_iter()
            .zip([op, left, right, waves as i64, result, i64::from(refused)])
            .map(|(k, v)| format!(r##""{k}": {{ "#bigint": "{v}" }}"##))
            .collect::<Vec<_>>()
            .join(", ");
        let index = self.states.len() + 1;
        self.states.push(format!(
            r##"    {{ "#meta": {{ "index": {index} }}, {fields} }}"##
        ));
    }

    fn check(self) {
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../proofs/lean/relational/Refined.lean"
        ));
        let vector = source
            .split_once("def vector : List Nat := [")
            .unwrap()
            .1
            .split_once(']')
            .unwrap()
            .0
            .split(',')
            .map(|s| s.trim().parse::<i64>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(self.vector, vector);
        let states = self.states.join(",\n");
        let produced = format!(
            r##"{{
  "#meta": {{ "format": "ITF" }},
  "vars": ["trace"],
  "states": [
    {{ "#meta": {{ "index": 0 }} }},
{states}
  ]
}}
"##
        );
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../proofs/quint/relational/refined.itf.json"
        );
        if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
            std::fs::write(path, &produced).unwrap();
        }
        assert_eq!(produced, std::fs::read_to_string(path).unwrap());
    }
}

#[test]
fn rotated_envelopes_and_refusals_follow_the_selected_revision() {
    let mut trace = Trace::default();
    let disk = RamDisk::new();
    let counts = Arc::<Counts>::default();
    let home = layout(&disk, 8, 2, counts.clone(), 1);
    let (s, ids, _) = seed(&home, 2);
    let who = s.principal();
    counts.calls.lock().unwrap().clear();
    counts.layers.store(0, SeqCst);
    for (op, active) in [(1, true), (1, false), (2, true)] {
        if op == 2 {
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        }
        let report = change(&s, ids[0], op == 2, active).unwrap();
        assert_plan(report, &counts, 2);
        trace.record(op, observe(&s, &ids), report.dag_waves, false);
        if !active {
            // After retraction only the new disjoint images persist.
            let (_, edit) = s
                .observe_publication(|session| {
                    session.act(Edit::ops(vec![
                        TimetableOp::SetBookingArea {
                            booking: ids[1],
                            area: area(1.),
                        },
                        TimetableOp::SetBookingArea {
                            booking: ids[2],
                            area: area(2.),
                        },
                    ]))
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap();
            let touch = edit.derived();
            assert_eq!(touch.dag_waves, 1);
            assert_eq!(touch.dag_nodes_executed, 2);
            trace.record(8, observe(&s, &ids), touch.dag_waves, false);
            counts.calls.lock().unwrap().clear();
            counts.layers.store(0, SeqCst);
        }
    }
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(observe(&s, &ids), [0, 3, 2]);
    trace.record(3, observe(&s, &ids), 0, false);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(observe(&s, &ids), [8, 9, 3]);
    trace.record(4, observe(&s, &ids), 0, false);
    drop(s);
    drop(home);
    for op in [5, 6] {
        let home = layout(&disk, 8, 2, Arc::default(), 1);
        let s = home.session(who).unwrap();
        assert_eq!(observe(&s, &ids), [8, 9, 3]);
        trace.record(op, observe(&s, &ids), 0, false);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    }
    let home = layout(&disk, 8, 2, Arc::default(), 2);
    let s = home.session(who).unwrap();
    let result = s.observe_publication(|s| {
        s.act(Edit::ops(vec![
            TimetableOp::SetBookingMarker {
                booking: ids[0],
                marker: false,
            },
            TimetableOp::SetBookingStart {
                booking: ids[0],
                start: 1,
            },
        ]))
    });
    let (_, receipt) = result.unwrap();
    let receipt = receipt.unwrap();
    trace.record(7, observe(&s, &ids), receipt.derived().dag_waves, false);
    let (values, waves) = super::super::edits::vacated();
    trace.record(9, values, waves, false);
    for (i, (values, waves)) in super::super::stock::run(4, false)
        .0
        .into_iter()
        .chain(super::super::stock::run(4, true).0)
        .enumerate()
    {
        trace.record(10 + i as i64, values, waves, false);
    }
    let (values, waves) = super::super::stock::cascade::bridge(4);
    trace.record(13, values, waves, false);
    trace.check();
}
