//! The public two-facade journey replayed by ReviewedGraphTrace.
use super::*;

fn integer(value: i64) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

#[test]
fn published_graph_follows_the_reviewed_transition() {
    let (_home, s, state) = setup();
    let (order, source, [a, b]) = diverge(&s, false);
    let choices = Resolutions::new();
    let mut proposed = 0;
    let mut states = Vec::new();
    let mut plan = None;
    let total = |pin: &PinnedSnapshot<Sales>| {
        pin.query(Totals { order })
            .unwrap()
            .rows()
            .iter()
            .map(|r| pin.row(r.id().unwrap()).unwrap())
            .find(|r| !r.surcharge)
            .unwrap()
            .amount
    };
    for op in [
        "diverged", "review", "refuse", "drift", "land", "undo", "redo",
    ] {
        let mut outcome = "ok";
        match op {
            "diverged" => {}
            "review" => {
                let review = s.branches().preview_merge(source, &choices).unwrap();
                proposed = total(&review.candidate(&s).unwrap().unwrap());
                plan = Some(review.digest());
            }
            "undo" => {
                s.history().undo().unwrap();
            }
            "redo" => {
                s.history().redo().unwrap();
            }
            _ => {
                {
                    let mut control = state.lock().unwrap();
                    control.refuse = op == "refuse";
                    control.offset = i64::from(op == "drift");
                }
                if let Err(error) = s.branches().merge_branch(source, &choices, plan, None) {
                    outcome = match error.spec().code {
                        "REL_RECOMPUTE_REFUSED" => "refused",
                        "REL_MERGE_PLAN_CHANGED" => "changed",
                        _ => panic!("{error:?}"),
                    };
                }
            }
        }
        let pin = s.pin().unwrap();
        let mut names = 0;
        for row in pin.query(Totals { order }).unwrap().rows() {
            names += i64::from(pin.name_of(row.id().unwrap().id()).unwrap().is_some());
        }
        let edges = i64::try_from(pin.neighbors::<Has>(order, 10).unwrap().rows().count()).unwrap();
        states.push(format!(
            "    {{ \"#meta\": {{ \"index\": {} }}, \"op\": \"{op}\", \"left\": {}, \"right\": {}, \"total\": {}, \"names\": {}, \"edges\": {}, \"proposed\": {}, \"outcome\": \"{outcome}\" }}",
            states.len(), integer(pin.row(a).unwrap().amount),integer(pin.row(b).unwrap().amount),
            integer(total(&pin)),integer(names),integer(edges),integer(proposed)
        ));
    }
    let produced = format!("{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",states.join(",\n"));
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/reviewed_graph.itf.json"
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, produced).unwrap();
    } else {
        assert_eq!(produced, std::fs::read_to_string(path).unwrap());
    }
}
