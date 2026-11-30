//! A content-backed case switches like any other case: the transition clears
//! it with its siblings, and a new certificate replaces the old one.
use super::schema::Solve;
use super::sketch::{SolveInput, SolveSketch};
use super::{Sketches, Store};

fn constrained(degrees_of_freedom: u64, certificate: &[u8]) -> SolveInput {
    SolveInput::Constrained {
        degrees_of_freedom,
        certificate: certificate.to_vec(),
    }
}

fn solve(sketches: &Sketches, solve: SolveInput) {
    sketches
        .session()
        .run(SolveSketch {
            sketch: 3,
            solve,
            clear_first: false,
        })
        .unwrap_or_else(|denial| panic!("writes_one_of admits every case: {denial:?}"));
}

#[test]
fn attaching_after_a_pending_case_clear_publishes_the_replacement_in_the_same_candidate() {
    let sketches = Sketches::open(Store::Memory, "same-candidate");
    sketches.create(3, b"outline", constrained(2, b"certificate-a"));
    assert_eq!(
        sketches.content(3).certificate.as_deref(),
        Some(&b"certificate-a"[..])
    );

    sketches
        .session()
        .run(SolveSketch {
            sketch: 3,
            solve: constrained(1, b"certificate-b"),
            clear_first: true,
        })
        .expect("one candidate clears the case and then attaches and writes its replacement");

    assert_eq!(
        sketches.content(3).certificate.as_deref(),
        Some(&b"certificate-b"[..])
    );
    assert!(matches!(
        sketches.view(3).solve,
        Solve::Constrained {
            degrees_of_freedom: 1,
            ..
        }
    ));
}

#[test]
fn switching_through_the_unit_case_and_back_publishes_only_the_new_certificate() {
    for store in [Store::Memory, Store::Directory] {
        let sketches = Sketches::open(store, "solve");
        sketches.create(3, b"outline", constrained(2, b"certificate-a"));
        let first = sketches.view(3).solve;
        assert_eq!(
            sketches.content(3).certificate.as_deref(),
            Some(&b"certificate-a"[..]),
            "{store:?}"
        );

        // The projection refuses a second active case, so each read also
        // proves that no sibling survived the switch.
        solve(&sketches, SolveInput::Unsolved);
        assert_eq!(sketches.view(3).solve, Solve::Unsolved, "{store:?}");
        assert_eq!(sketches.content(3).certificate, None, "{store:?}");

        solve(&sketches, constrained(1, b"certificate-b"));
        let second = sketches.view(3).solve;
        assert_ne!(second, first, "{store:?}");
        assert!(matches!(
            second,
            Solve::Constrained {
                degrees_of_freedom: 1,
                ..
            }
        ));

        let sketches = sketches.reopen();
        let content = sketches.content(3);
        assert_eq!(content.certificate.as_deref(), Some(&b"certificate-b"[..]));
        assert_eq!(content.outline, b"outline", "{store:?}");
        assert_eq!(sketches.view(3).solve, second, "{store:?} after reopen");
    }
}

#[test]
fn rewriting_the_held_content_case_replaces_its_certificate_in_one_transition() {
    let sketches = Sketches::open(Store::Memory, "rewrite");
    sketches.create(3, b"outline", constrained(2, b"certificate-a"));
    solve(&sketches, constrained(2, b"certificate-c"));
    assert_eq!(
        sketches.content(3).certificate.as_deref(),
        Some(&b"certificate-c"[..])
    );
}
