//! Public observed channels use the same authority and clock on each Home.
pub(super) mod fixture;
mod reactive;
mod reading;
mod related_scope;

use std::time::Duration;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionTimeController,
    eligibility::{WorthQueryAbilityEligibility, WorthQueryEligibilityQuestion},
    observed::{ObservedDenial, ObservedPublication, ObservedReadingDenial, ObservedValue},
    primary_graph::{WorthQueryReadingDenial, WorthQuerySessionReadingDenial},
    WorthQueryReadDenial,
};

use crate::test_directory::TestDirectory;
use fixture::{open, session, source_ability, Local, Sample, SourceRow, Status};

#[test]
fn freshness_and_key_authority_agree_on_memory_and_directory_homes() {
    let directory = TestDirectory::new("observed-freshness");
    for path in [None, Some(directory.path())] {
        let time = WorthQueryAdmissionTimeController::new().unwrap();
        time.hold();
        let clock = time.clock();
        let home = open(path, &clock, 2);
        let first = session(&home, &clock, "first");
        let scope = |key| {
            WorthQueryEligibilityQuestion::new(
                Local,
                source_ability::Publish::reference(),
                SourceRow::COL.source_id,
                key,
            )
        };
        assert_eq!(
            first.eligibility(&scope(0)).unwrap(),
            WorthQueryAbilityEligibility::Eligible
        );
        assert_eq!(
            first.eligibility(&scope(2)).unwrap(),
            WorthQueryAbilityEligibility::Denied
        );
        let observed = first.observed();
        let before = home.committed_basis_version();
        let sample = Sample { pending: 7 };
        assert_eq!(
            observed.read::<Status<1>>(0).unwrap(),
            ObservedValue::Absent
        );
        assert_eq!(
            *first.read::<reading::SourceStatus>(&0, &()).unwrap(),
            ObservedValue::Absent
        );
        assert!(matches!(
            observed.publish::<Status<1>>(ObservedPublication {
                key: 2,
                value: sample
            }),
            Err(ObservedDenial::PermissionDenied)
        ));
        let other = session(&home, &clock, "second");
        let private = Sample { pending: 9 };
        other
            .observed()
            .publish::<Status<1000>>(ObservedPublication {
                key: 2,
                value: private,
            })
            .unwrap();
        assert!(matches!(
            observed.read::<Status<1000>>(2),
            Err(ObservedDenial::PermissionDenied)
        ));
        assert!(matches!(
            observed.watch::<Status<1000>>(2),
            Err(ObservedDenial::PermissionDenied)
        ));
        assert_eq!(
            other.observed().read::<Status<1>>(2).unwrap(),
            ObservedValue::Absent
        );

        let receipt = observed
            .publish::<Status<1>>(ObservedPublication {
                key: 0,
                value: sample,
            })
            .unwrap();
        assert_eq!(receipt.observed_at, Duration::ZERO);
        assert_eq!(
            *first.read::<reading::SourceStatus>(&0, &()).unwrap(),
            ObservedValue::Fresh {
                value: sample,
                observed_at: Duration::ZERO
            }
        );
        assert!(matches!(
            first
                .pin_snapshot()
                .unwrap()
                .read::<reading::SourceStatus>(&0, &()),
            Err(WorthQueryReadDenial::Reading(
                WorthQuerySessionReadingDenial::Reading(WorthQueryReadingDenial::Observed(
                    ObservedReadingDenial::LiveHeadRequired
                ))
            ))
        ));
        assert_eq!(receipt.next_wake, Duration::from_secs(15));
        assert_eq!(
            observed.next_wake::<Status<1>>(0).unwrap(),
            Some(Duration::from_secs(15))
        );
        assert!(matches!(
            observed.publish::<Status<1>>(ObservedPublication {
                key: 1,
                value: sample
            }),
            Err(ObservedDenial::ObservedCapacityExceeded)
        ));
        assert_eq!(
            observed.read::<Status<1>>(1).unwrap(),
            ObservedValue::Absent
        );

        time.advance(Duration::from_secs(16)).unwrap();
        assert_eq!(
            observed.reader().read::<Status<1>>(0).unwrap(),
            ObservedValue::Stale {
                last_value: sample,
                expired_at: Duration::from_secs(15),
            }
        );
        assert_eq!(
            *first.read::<reading::SourceStatus>(&0, &()).unwrap(),
            ObservedValue::Stale {
                last_value: sample,
                expired_at: Duration::from_secs(15),
            }
        );
        assert_eq!(observed.next_wake::<Status<1>>(0).unwrap(), None);
        assert_eq!(home.committed_basis_version(), before);
    }
}

#[test]
fn equal_payload_at_a_later_tick_renews_the_deadline() {
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let clock = time.clock();
    let home = open(None, &clock, 1);
    let session = session(&home, &clock, "first");
    let observed = session.observed();
    let sample = ObservedPublication {
        key: 0,
        value: Sample { pending: 7 },
    };
    observed.publish::<Status<1>>(sample).unwrap();
    time.advance(Duration::from_secs(10)).unwrap();
    observed.publish::<Status<1>>(sample).unwrap();
    time.advance(Duration::from_secs(6)).unwrap();
    assert_eq!(
        observed.read::<Status<1>>(0).unwrap(),
        ObservedValue::Fresh {
            value: sample.value,
            observed_at: Duration::from_secs(10),
        }
    );
    assert_eq!(
        observed.next_wake::<Status<1>>(0).unwrap(),
        Some(Duration::from_secs(25))
    );
}
