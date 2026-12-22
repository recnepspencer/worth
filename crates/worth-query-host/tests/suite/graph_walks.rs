//! Typed graph reads through the front door: a walk, a row's neighbours
//! and one edge, each typed by the relation's endpoints, bounded, and
//! disclosed exactly as the reader may observe the rows and edges.

pub(super) mod program;

mod batch;
mod disclosure;
mod edge_diff;
mod shapes;

#[test]
fn a_graph_read_typed_with_the_wrong_endpoint_does_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/graph_read_wrong_endpoint.rs");
    cases.compile_fail("tests/suite/ui/component_undeclared_alias.rs");
}
