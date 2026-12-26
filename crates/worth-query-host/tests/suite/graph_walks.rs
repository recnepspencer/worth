//! Typed graph reads through the front door: a walk, a row's neighbours
//! and one edge, each typed by the relation's endpoints, bounded, and
//! disclosed exactly as the reader may observe the rows and edges.

pub(super) mod program;

mod batch;
mod disclosure;
mod edge_diff;
mod projected_reopen;
mod shapes;
