use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionTimeController,
    observed::{ObservedPublication, ObservedValue},
    DEFAULT_HOST_EXECUTION_POLICY,
};

use crate::observed::fixture::{open, session, Home, ObservedProgram, Sample, Status};
use crate::test_directory::TestDirectory;

fn history_count(home: &Home, session: &worth_query_host::Session<'_, ObservedProgram>) -> usize {
    let branches = home.branches();
    let inventory = branches
        .observe_installed_product_branches(session)
        .unwrap();
    let [head] = inventory.branches() else {
        panic!("fixture has one branch")
    };
    let mut cursor = branches.open_exact_history(session, head).unwrap();
    let mut count = 0;
    loop {
        let (page, next) = branches.exact_history_page(session, &cursor).unwrap();
        if page.commit().is_none() {
            return count;
        }
        count += 1;
        cursor = next;
    }
}

#[test]
fn observation_volume_creates_no_media_writes_or_recovered_entries() {
    let directory = TestDirectory::new("observed-volume");
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let clock = time.clock();
    let reopen = || open(Some(directory.path()), &clock, 1000);
    let home = reopen();
    let media = home
        .storage()
        .media_counter_observer()
        .expect("directory counters");
    let basis = home.committed_basis_version();
    let initial_history = {
        let session = session(&home, &clock, "first");
        let observed = session.observed();
        let history = history_count(&home, &session);
        let baseline = media.snapshot();
        for pending in 0..50_000 {
            let sample = ObservedPublication {
                key: pending % 100,
                value: Sample { pending },
            };
            observed.publish::<Status<1000>>(sample).unwrap();
        }
        assert_eq!(home.committed_basis_version(), basis);
        assert_eq!(
            media.snapshot(),
            baseline,
            "publishing performed no Store I/O"
        );
        assert_eq!(history_count(&home, &session), history);
        for key in 100..1000 {
            observed
                .publish::<Status<1000>>(ObservedPublication {
                    key,
                    value: Sample { pending: key },
                })
                .unwrap();
        }
        for key in 0..1000 {
            assert!(matches!(
                observed.read::<Status<1000>>(key).unwrap(),
                ObservedValue::Fresh { .. }
            ));
        }
        history
    };
    home.checkpoint(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();

    let home = reopen();
    let session = session(&home, &clock, "first");
    for key in 0..1000 {
        assert_eq!(
            session.observed().read::<Status<1000>>(key).unwrap(),
            ObservedValue::Absent
        );
    }
    assert_eq!(history_count(&home, &session), initial_history);
}
