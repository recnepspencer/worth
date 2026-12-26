use crate::suite::fixture::{editor_home, PartCount};
use worth_query_host::Reading;

#[test]
fn one_production_and_a_clean_hit_match_the_reading_trace() {
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let mut runs = 0;
    let mut states = vec!["    {}".to_owned()];
    for op in ["produce", "reuse"] {
        let value = pin
            .produce::<PartCount>(Reading::self_contained_untracked(b"trace"), |_| {
                runs += 1;
                Ok(7)
            })
            .unwrap();
        let nodes = home.diagnostics().reading_stats().nodes;
        states.push(format!(
            r#"    {{ "op": "{op}", "value": {value}, "nodes": {nodes}, "runs": {runs} }}"#
        ));
    }
    let states = states.join(",\n");
    let produced = format!(
        r#"{{
  "vars": ["s", "runs"],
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
