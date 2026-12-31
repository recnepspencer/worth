//! Typed index probes refuse wrong key types, wrong spatial dimensions, and
//! mismatched probe families at compile time.

use std::collections::BTreeSet;
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, SpatialBox, WorthEntity, WorthIndex,
};
use worth_query_host::{PinnedSnapshot, SnapshotRead};
use worth_query_host::{OrderedProbe, SetProbe};

#[derive(WorthEntity)]
#[worth(name = "probe.entry")]
pub struct Entry {
    pub number: i64,
    pub end: i64,
    pub area: SpatialBox<2>,
    pub tags: BTreeSet<i64>,
}

#[derive(WorthIndex)]
#[worth(name = "probe.ordered", on = Entry, ordered(number))]
pub struct ByNumber;

#[derive(WorthIndex)]
#[worth(name = "probe.area", on = Entry, spatial(area))]
pub struct ByArea;

#[derive(WorthIndex)]
#[worth(name = "probe.tags", on = Entry, each(tags))]
pub struct ByTag;

#[derive(WorthIndex)]
#[worth(name = "probe.span", on = Entry, interval(number, end))]
pub struct BySpan;

worth_program! {
    pub struct Probes;
    name: "probe",
    declare: [Entry, ByNumber, ByArea, ByTag, BySpan],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn wrong_probes(pin: &PinnedSnapshot<Probes>) {
    let _ = pin.probe::<ByTag>(SetProbe::Exact(3u64));
    let _ = pin.probe::<ByTag>(SetProbe::Exact(String::from("3")));
    let _ = pin.probe::<BySpan>(3u64);
    let box3 = SpatialBox::new([0.0; 3], [1.0; 3]).unwrap();
    let _ = pin.probe::<ByArea>(box3);
    let _ = pin.probe::<ByArea>(SetProbe::Exact(0i64));
    let _ = pin.probe::<ByNumber>(OrderedProbe::Exact(3u64));
}

fn main() {}
