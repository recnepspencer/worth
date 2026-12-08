//! ITF projection of the actual overlay outcomes into the Quint admission model.
pub(super) struct AdmissionOutcomes {
    pub(super) exact: bool,
    pub(super) foreign: bool,
    pub(super) moved: bool,
    pub(super) upgraded: bool,
    pub(super) wrong_scope: bool,
    pub(super) corrupt: bool,
}

pub(super) fn write(outcomes: AdmissionOutcomes) {
    let Some(path) = std::env::var_os("WORTH_SIGNAL_OVERLAY_ITF") else {
        return;
    };
    let mut states = vec!["{}".to_owned()];
    for (branch, commit, schema, scope, checksum, hit) in [
        (0, 0, 0, 0, 0, outcomes.exact),
        (1, 0, 0, 0, 0, outcomes.foreign),
        (0, 1, 0, 0, 0, outcomes.moved),
        (0, 0, 1, 0, 0, outcomes.upgraded),
        (0, 0, 0, 1, 0, outcomes.wrong_scope),
        (0, 0, 0, 0, 1, outcomes.corrupt),
    ] {
        states.push(format!(
            r#"{{"branch":{branch},"commit":{commit},"schema":{schema},"scope":{scope},"checksum":{checksum},"hit":{hit}}}"#,
        ));
    }
    std::fs::write(path, format!(r#"{{"states":[{}]}}"#, states.join(","))).unwrap();
}
