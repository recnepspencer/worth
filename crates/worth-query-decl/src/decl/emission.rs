//! Emission metadata is part of the schema, independent of pending values.
use crate::row::WorthRow;
use worth_value::TypeFingerprint;

pub enum Authored {}
pub enum Emitted {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyLife {
    Owner,
    Authored,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct KeyDecl {
    pub name: &'static str,
    pub version: u16,
    pub fingerprint: TypeFingerprint,
    pub life: KeyLife,
}

#[doc(hidden)]
// v2-guard: law-trait
pub trait __Emission: WorthRow {
    type Allowed;
    const ADDRESSABLE: bool = false;
}
