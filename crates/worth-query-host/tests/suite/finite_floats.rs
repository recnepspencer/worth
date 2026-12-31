//! Parameter matching and expression filters see the same numeric zero.
use super::fixture::{config, principal, EDITOR};
use worth_query_decl::{
    worth_program, BranchAuthorization, CanonicalF64, RebacPolicy, WorthAction, WorthQuery,
    WorthSchema,
};
use worth_query_host::{Acted, Home, RamDisk, RamMedia, Run, SnapshotRead};

#[derive(WorthSchema)]
#[worth(entity = "measure.sample")]
pub struct Sample {
    pub reading: CanonicalF64,
}

#[derive(WorthAction)]
#[worth(action = "measure.record", writes(Sample))]
pub struct Record {}

#[derive(WorthQuery)]
#[worth(query = "measure.matching", from = Sample, public, order_by(reading))]
pub struct Matching {
    pub reading: CanonicalF64,
}

#[derive(WorthQuery)]
#[worth(query = "measure.zero", from = Sample, public, order_by(reading), filter = "reading == 0.0")]
pub struct Zero;

worth_program! {
    pub struct Measures;
    name: "measure.program", entities: [Sample], actions: [Record], queries: [Matching, Zero],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn either_zero_parameter_and_the_expression_select_the_same_stored_row() {
    let home = Home::<Measures>::open(RamMedia::new(&RamDisk::new()), config())
        .unwrap()
        .0;
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let negative = CanonicalF64::from_f64(-0.0).unwrap();
    s.act::<Record, _>(Run::Fresh, s.principal(), None, |w| {
        w.insert(Sample {
            reading: CanonicalF64::from_f64(1.0).unwrap(),
        })?;
        w.insert(Sample { reading: negative })
    })
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let filtered = pin.query(Zero).unwrap();
    assert_eq!(filtered.rows().len(), 1);
    for reading in [negative, CanonicalF64::ZERO] {
        let matched = pin.query(Matching { reading }).unwrap();
        assert_eq!(matched.rows().len(), 1);
        assert_eq!(matched.rows()[0].entity(), filtered.rows()[0].entity());
    }
}
