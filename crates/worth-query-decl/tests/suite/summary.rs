use worth_query_decl::{
    validate_summary, Error, ExactSum, Reduced, WorthBinaryValue, WorthSummary,
};

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "summary.sample", version = 1)]
struct Sample<const N: usize, const WIDTH: usize, const OP: u8>(Option<u8>);

impl<const N: usize, const WIDTH: usize, const OP: u8> WorthSummary for Sample<N, WIDTH, OP> {
    const MAX_WIRE_BYTES: usize = WIDTH;
    fn empty() -> Self {
        Self(None)
    }
    fn combine(&self, later: &Self) -> Self {
        match OP {
            1 => self.clone(),
            2 => later.clone(),
            3 if self.0 == Some(2) && later.0 == Some(2) => Self(None),
            _ => Self(self.0.max(later.0)),
        }
    }
    fn samples() -> Vec<Self> {
        (0..N)
            .map(|n| Self(Some(u8::try_from(n).unwrap())))
            .collect()
    }
}

fn refused<S: WorthSummary>(law: &'static str) {
    assert_eq!(
        validate_summary::<S>(),
        Err(Error::UnlawfulSummary {
            reduction: std::any::type_name::<S>(),
            law
        })
    );
}

#[test]
fn admission_checks_both_identities_triples_and_bounds() {
    validate_summary::<ExactSum<u8>>().unwrap();
    validate_summary::<Reduced<ExactSum<u8>>>().unwrap();
    validate_summary::<Sample<16, 1024, 0>>().unwrap();
    refused::<Sample<2, 2, 0>>("sample count");
    refused::<Sample<17, 2, 0>>("sample count");
    refused::<Sample<3, 1, 0>>("wire bound");
    refused::<Sample<3, 1025, 0>>("wire bound");
    refused::<Sample<3, 2, 1>>("left identity");
    refused::<Sample<3, 2, 2>>("right identity");
    refused::<Sample<3, 2, 3>>("associativity");
}
