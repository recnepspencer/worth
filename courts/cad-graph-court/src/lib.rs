//! Instruments and the synthetic graph model for the worth-relational
//! courts. [`allocations_during`] counts heap allocations through a global
//! allocator the court installs; [`model`] builds face/edge/vertex graphs
//! through the public relational API only; [`Class`] declares and fills
//! co-disclosure classes; [`slots`] damages and heals
//! the page slots of a home on `FsMedia`.

mod allocations;
mod classes;
mod model;
pub mod slots;

pub use allocations::{allocations_during, byte_balance, peak_bytes_during, Allocated};
pub use classes::Class;
pub use model::{
    body, clock, config, face_box, reader, schema, schema_observed, Body, ADJACENT, AREA, BOUNDS,
    EDGE, ENDS, FACE, HOME, LOOPS, POINT, READER, READER_GRANT, READING, SCOPE, TAG, VERTEX,
};
