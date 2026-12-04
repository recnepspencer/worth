//! ITF projection of the actual overlay outcomes into the Quint admission model.
pub(super) fn write(exact: bool, foreign: bool, moved: bool, upgraded: bool, corrupt: bool) {
    let Some(path) = std::env::var_os("WORTH_SIGNAL_OVERLAY_ITF") else {
        return;
    };
    let mut states = vec!["{}".to_owned()];
    for (branch, commit, schema, checksum, hit) in [
        (0, 0, 0, 0, exact),
        (1, 0, 0, 0, foreign),
        (0, 1, 0, 0, moved),
        (0, 0, 1, 0, upgraded),
        (0, 0, 0, 1, corrupt),
    ] {
        states.push(format!(
            r#"{{"branch":{branch},"commit":{commit},"schema":{schema},"checksum":{checksum},"hit":{hit}}}"#,
        ));
    }
    std::fs::write(path, format!(r#"{{"states":[{}]}}"#, states.join(","))).unwrap();
}
