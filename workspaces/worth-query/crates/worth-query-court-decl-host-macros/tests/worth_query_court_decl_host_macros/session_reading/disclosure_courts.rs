//! Whose answer a governed reading may keep.
use worth_query_execution::facade::{
    application_installation::WorthQueryApplicationPreparationDenial,
    primary_graph::{WorthQueryPrimaryGraphInstallationDenialKind, WorthQuerySessionReadingDenial},
};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, WorthQueryReadDenial,
};

use super::program::{self, AREA, BODY_IDS, DISABLED_OWNER, OUTSIDER, OWNERS};
use super::readings::{Display, Governed, Probe};
use super::Studio;

#[test]
fn a_disabled_principal_is_refused_even_when_the_shared_memo_has_the_answer() {
    let studio = Studio::open();
    let body = BODY_IDS[0];
    let owner = studio.session();
    let warm = owner.read::<Display>(&body, &1).unwrap();
    let disabled = studio.session_of(DISABLED_OWNER);

    assert!(matches!(
        disabled.read::<Display>(&body, &1),
        Err(WorthQueryReadDenial::Reading(
            WorthQuerySessionReadingDenial::Principal(_)
        ))
    ));
    assert!(std::sync::Arc::ptr_eq(
        &warm,
        &owner.read::<Display>(&body, &1).unwrap()
    ));
    assert_eq!(studio.probe.computes(), 1);
}

#[test]
fn a_governed_reading_keeps_each_principal_its_own_answers() {
    let studio = Studio::open();
    let body = BODY_IDS[0];
    for (index, owner) in OWNERS.into_iter().enumerate() {
        let session = studio.session_of(owner);
        for _ in 0..2 {
            let size = session.read::<Governed>(&body, &()).unwrap();
            assert_eq!(*size, AREA);
            // No answer crosses principals; each is kept for its own.
            assert_eq!(studio.probe.computes(), index + 1);
        }
    }
    assert!(matches!(
        studio.session_of(OUTSIDER).read::<Governed>(&body, &()),
        Err(WorthQueryReadDenial::Reading(
            WorthQuerySessionReadingDenial::Authorization(_)
        ))
    ));
    assert_eq!(studio.probe.computes(), OWNERS.len());
}

#[test]
fn a_governed_memo_without_a_disclosure_scope_is_refused_at_installation() {
    let clock = WorthQueryAdmissionClock::system();
    let probe = Probe::default();
    let Err(denial) = program::open(&clock, &probe, true) else {
        panic!("the undisclosed memo installed");
    };
    let refusal = denial.home_refusal().expect("the Home refused");
    let Some(WorthQueryApplicationPreparationDenial::Contributions(cause)) =
        refusal.phase().preparation_denial()
    else {
        panic!("the undisclosed memo reached the Home: {denial:?}");
    };
    assert_eq!(
        cause.kind(),
        WorthQueryPrimaryGraphInstallationDenialKind::ReadingMemoUndisclosed
    );
    assert!(
        cause
            .to_string()
            .contains("disclosure_scope_key = principal"),
        "{cause}"
    );
}
