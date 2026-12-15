//! The text formats external clients and browsers speak: strict JSON and
//! form encoding. Each reader refuses anything ambiguous rather than
//! choosing a reading.
pub(crate) mod form;
pub(crate) mod json;
