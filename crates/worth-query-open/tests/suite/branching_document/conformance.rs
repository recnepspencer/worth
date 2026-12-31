use super::*;

#[test]
fn scoped_membership_matches_lean_vectors() {
    let home = open(&RamDisk::new(), Calls::default());
    let s = home.session(principal(&home, "author", OWNER)).unwrap();
    let [_, a, b, join, _] = seed(&s);
    let source = include_str!("../../../../../proofs/lean/predecessor/Predecessor.lean");
    let body = source
        .lines()
        .find(|s| s.starts_with("def vectors "))
        .unwrap();
    let data = body.split_once(":= [").unwrap().1.trim_end_matches(']');
    for row in data.split(", ") {
        let mut values = row.trim_matches(['(', ')']).split(',');
        let mut next = || values.next().unwrap().parse::<i64>().unwrap();
        let (left, right, expected) = (next(), next(), next());
        s.act(Run::fresh(Change {
            ops: worth_query_decl::BoundedVec::new(vec![
                DocOp::SetStart {
                    row: a,
                    start: left,
                },
                DocOp::SetStart {
                    row: b,
                    start: right,
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
        assert_eq!(result(&s, join), expected as u64);
    }
}

#[test]
fn scoped_wakes_and_refusal_match_quint_trace() {
    let calls = Calls::default();
    let home = open(&RamDisk::new(), calls.clone());
    let who = principal(&home, "author", OWNER);
    let s = home.session(who).unwrap();
    let [root, a, b, join, last] = seed(&s);
    let mut trace = String::from("{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [\n    { \"#meta\": { \"index\": 0 } }");
    for op in 1..=5 {
        let refused = match op {
            1 => false,
            5 => s
                .act(Run::fresh(RelateDependsOn {
                    from: root,
                    to: last,
                }))
                .and_then(Acted::executed)
                .is_err(),
            _ => {
                move_span(
                    &s,
                    if op == 2 { b } else { a },
                    if op == 4 { 4 } else { 12 },
                );
                false
            }
        };
        let ran = calls.lock().unwrap().contains(&4);
        calls.lock().unwrap().clear();
        let fields = [
            ("op", op),
            ("result", result(&s, join)),
            ("last", result(&s, last)),
            ("ran", u64::from(ran)),
            ("refused", u64::from(refused)),
        ]
        .map(|(k, v)| format!(r##""{k}": {{ "#bigint": "{v}" }}"##))
        .join(", ");
        trace.push_str(&format!(
            ",\n    {{ \"#meta\": {{ \"index\": {op} }}, {fields} }}"
        ));
    }
    trace.push_str("\n  ]\n}\n");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/predecessor.itf.json"
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, &trace).unwrap();
    }
    assert_eq!(trace, std::fs::read_to_string(path).unwrap());
}
