//! Attaching content is a write of its column: an operation that may write
//! and clear everything else in the group still may not attach a certificate.
use worth_query_host::facade::primary_graph::WorthQueryApplicationAttemptDenialKind as Refusal;

use super::schema::Solve;
use super::sketch::{SolveInput, SolveWithoutCertificate};
use super::{refused_write, Sketches, Store};

#[test]
fn attaching_a_certificate_without_its_column_grant_refuses_and_changes_nothing() {
    let sketches = Sketches::open(Store::Memory, "authority");
    sketches.create(
        5,
        b"outline",
        SolveInput::Constrained {
            degrees_of_freedom: 2,
            certificate: b"certificate-a".to_vec(),
        },
    );
    let before = (sketches.view(5), sketches.content(5));

    let denial = sketches
        .session()
        .run(SolveWithoutCertificate {
            sketch: 5,
            solve: SolveInput::Constrained {
                degrees_of_freedom: 1,
                certificate: b"certificate-b".to_vec(),
            },
        })
        .expect_err("the operation may not write the certificate column");
    assert_eq!(refused_write(&denial).kind(), Refusal::UndeclaredEffect);
    assert_eq!((sketches.view(5), sketches.content(5)), before);

    // The same operation switches to the scalar-free case it covers.
    sketches
        .session()
        .run(SolveWithoutCertificate {
            sketch: 5,
            solve: SolveInput::Unsolved,
        })
        .unwrap_or_else(|denial| panic!("the unit case needs no certificate: {denial:?}"));
    assert_eq!(sketches.view(5).solve, Solve::Unsolved);
}
