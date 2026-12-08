//! Informal Trace Format projection of the observed generation file.

use serde_json::json;

pub(super) fn emit(seed: u64, observations: [(&str, bool); 5]) {
    let Some(directory) = std::env::var_os("WORTH_STORE_RETIREMENT_ITF_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let states = observations.into_iter().enumerate().map(|(index, (stage, visible))| {
        json!({ "#meta": { "index": index }, "stage": stage, "visible": visible })
    }).collect::<Vec<_>>();
    let trace = json!({
        "#meta": { "format": "ITF", "format-description": "https://apalache-mc.org/docs/adr/015adr-trace.html" },
        "vars": ["stage", "visible"],
        "states": states,
    });
    std::fs::write(
        directory.join(format!("retirement_{seed}.itf.json")),
        trace.to_string(),
    )
    .unwrap();
}
