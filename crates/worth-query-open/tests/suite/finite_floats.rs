//! Parameter matching and expression filters see the same numeric zero.
use super::fixture::{config, principal, EDITOR};
use worth_query_decl::{
    worth_program, BranchAuthorization, CanonicalF64, RebacPolicy, WorthEntity, WorthQuery,
};
use worth_query_host::{Acted, Draft, Error, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "measure.sample")]
pub struct Sample {
    pub reading: CanonicalF64,
}

#[worth_query_host::action(name = "measure.record", writes(Sample))]
pub fn record(w: &mut Draft<'_, Measures, Record>, negative: CanonicalF64) -> Result<(), Error> {
    w.insert(Sample {
        reading: CanonicalF64::from_f64(1.0).unwrap(),
    })?;
    w.insert(Sample { reading: negative })?;
    Ok(())
}

#[derive(WorthQuery)]
#[worth(name = "measure.matching", from = Sample, public, order_by(reading))]
pub struct Matching {
    pub reading: CanonicalF64,
}

#[derive(WorthQuery)]
#[worth(name = "measure.zero", from = Sample, public, order_by(reading), filter = "reading == 0.0")]
pub struct Zero;

worth_program! {
    pub struct Measures;
    name: "measure.program",

    declare: [Sample, Record, Matching, Zero],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn either_zero_parameter_and_the_expression_select_the_same_stored_row() {
    let home =
        worth_query_open::HomeBuilder::<Measures>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let negative = CanonicalF64::from_f64(-0.0).unwrap();
    s.act(Run::fresh(Record { negative }))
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
