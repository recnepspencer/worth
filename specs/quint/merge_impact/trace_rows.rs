// The Rust courts supply committed branch changes and actual host answers.
pub(super) fn seeded_impact_trace(name: &str, kind: &str, preview: impl Fn(bool, bool) -> bool) {
    use worth_dst::{DstRunner, Seed, Spec};

    let mut states = vec![String::from(
        r#"{"kind":"Naming","changed":false,"whole":false,"extended":false,"declared":false,"reported":false}"#,
    )];
    for seed in 0..128 {
        DstRunner::run(&Spec::new(Seed::new(seed), 0, 1), |_, runner| {
            let rng = runner.rng();
            let changed = rng.pick(&[false, true]);
            let whole = rng.pick(&[false, true]);
            let reported = preview(changed, whole);
            assert_eq!(reported, changed && whole, "{kind}, seed {seed}");
            states.push(format!(
                r#"{{"kind":"{kind}","changed":{changed},"whole":{whole},"extended":false,"declared":true,"reported":{reported}}}"#
            ));
            Ok::<_, std::io::Error>(())
        })
        .unwrap();
    }
    if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = std::path::Path::new(&dir).join(format!("merge_impact_{name}.itf.json"));
        std::fs::write(path, format!(r#"{{"states":[{}]}}"#, states.join(","))).unwrap();
    }
}
