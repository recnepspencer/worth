pub enum AuthoredCorrectionCandidateDenial {
    Identity(&'static str),
    Interrupted(
        worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption,
    ),
}
