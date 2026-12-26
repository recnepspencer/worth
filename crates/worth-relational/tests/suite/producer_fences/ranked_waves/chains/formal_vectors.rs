//! One pair of independent ranks and one intersecting pair, each after
//! stock. Read the actual boundary cells through the published spatial index.
use super::*;

const LEAN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proofs/lean/relational/SpeculativeWaves.lean"
));
const TRACE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proofs/quint/relational/speculative_waves.itf.json"
);

fn observe(collision: bool) -> [usize; 8] {
    let (mut twins, kernels, team, _) = stock();
    let x = if collision { 20 } else { 30 };
    twins.observed(
        |tx| {
            insert(tx, team, 2, 20);
            insert(tx, team, 3, x);
        },
        |at| {
            kernels.start(false);
            *kernels.gate.lock().unwrap() = at * 2;
        },
    );
    let mut tx = twins.db.begin(&twins.roots[1], 100);
    let mut boundaries = Vec::new();
    for id in tx
        .spatial(GRID, &Aabb::quantize([20.0; 3], [31.0; 3]).unwrap())
        .unwrap()
    {
        let [Value::Int(value), _] = *tx.get(id, SPAN).unwrap().unwrap() else {
            panic!()
        };
        if value != 1 {
            boundaries.push(usize::try_from(value).unwrap());
        }
    }
    boundaries.sort_unstable();
    let [left, right] = boundaries[..] else {
        panic!("{boundaries:?}")
    };
    let report = twins.reports[1];
    assert_eq!(report.speculated_attempted, 8);
    assert_eq!(kernels.calls[2].load(SeqCst), 1);
    [
        left,
        right,
        report.speculated_accepted,
        report.speculated_rejected,
        report.retained_across_rescan,
        kernels.calls[3].load(SeqCst),
        kernels.peak.load(SeqCst),
        report.max_in_flight,
    ]
}

#[test]
fn published_boundaries_and_retained_work_match_the_verified_runs() {
    let keys = [
        "left", "right", "accepted", "rejected", "retained", "calls", "peak", "width",
    ];
    let mut lines = vec![r##"    { "#meta": { "index": 0 } }"##.to_string()];
    let mut results = Vec::new();
    for collision in [false, true] {
        let values = observe(collision);
        results.extend(values[..6].iter().copied());
        let fields = keys
            .iter()
            .zip(values)
            .map(|(key, value)| format!(r##""{key}": {{ "#bigint": "{value}" }}"##))
            .collect::<Vec<_>>()
            .join(", ");
        let index = lines.len();
        lines.push(format!(
            r##"    {{ "#meta": {{ "index": {index} }}, "collision": {collision}, {fields} }}"##
        ));
    }
    let produced = format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        lines.join(",\n")
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(TRACE, &produced).unwrap();
    }
    let committed = std::fs::read_to_string(TRACE).unwrap();
    assert_eq!(produced, committed);
    let vector = LEAN
        .split_once("def waveVector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|v| v.trim().parse::<usize>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(results, vector);
}
