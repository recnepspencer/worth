//! A fresh-evaluating producer's operation may observe the output fields it
//! writes again and nothing else of its prior output, and sends nothing out.
use super::{admits_operation, admits_read, OutputRead};

const AREA: &str = "area";
const DRAFTS: &str = "settled_drafts";

fn writes_area(path: &&str) -> bool {
    *path == AREA
}

#[test]
fn a_read_of_no_output_or_of_an_output_identity_is_no_input() {
    assert!(admits_read(OutputRead::<&str>::Elsewhere, writes_area));
    assert!(admits_read(OutputRead::<&str>::Identity, writes_area));
}

#[test]
fn a_read_of_only_the_output_fields_written_again_is_no_input() {
    let read = OutputRead::Fields {
        whole: false,
        paths: &[AREA],
    };
    assert!(admits_read(read, writes_area));
}

#[test]
fn a_read_of_an_output_field_left_as_it_was_is_an_input() {
    let read = OutputRead::Fields {
        whole: false,
        paths: &[AREA, DRAFTS],
    };
    assert!(!admits_read(read, writes_area));
}

#[test]
fn a_whole_output_aspect_read_is_an_input_whatever_is_written() {
    let whole = OutputRead::Fields {
        whole: true,
        paths: &[AREA],
    };
    assert!(!admits_read(whole, |_: &&str| true));
    let unnamed = OutputRead::Fields {
        whole: false,
        paths: &[],
    };
    assert!(!admits_read(unnamed, |_: &&str| true));
}

#[test]
fn an_output_edge_or_a_dependency_closure_is_an_input() {
    assert!(!admits_read(OutputRead::<&str>::Unbounded, |_: &&str| true));
}

#[test]
fn an_external_effect_is_refused_whatever_is_read() {
    let reads = || {
        let read = [OutputRead::<&str>::Elsewhere, OutputRead::Identity];
        read.map(|read| (read, writes_area))
    };
    assert!(admits_operation(reads(), false));
    assert!(!admits_operation(reads(), true));
    assert!(!admits_operation(
        Vec::<(OutputRead<&str>, fn(&&str) -> bool)>::new(),
        true
    ));
}

#[test]
fn one_read_an_operation_may_not_make_refuses_the_whole_operation() {
    let fields = OutputRead::Fields {
        whole: false,
        paths: &[AREA],
    };
    let admitted = [
        (OutputRead::Identity, writes_area as fn(&&str) -> bool),
        (fields, writes_area),
    ];
    assert!(admits_operation(admitted, false));
    let unbounded = [
        (
            OutputRead::<&str>::Identity,
            writes_area as fn(&&str) -> bool,
        ),
        (OutputRead::Unbounded, writes_area),
    ];
    assert!(!admits_operation(unbounded, false));
}
