//! A named, ordered fold over the members of one disclosure class.
use crate::decl::WorthEntity;
use crate::decl::WorthSubject;
use crate::group::WorthGroup;
use crate::{
    decl::ClassChild, decl::ReductionDecl, decl::ReductionLaw, Error, ExactSum, WorthBinaryValue,
    WorthSummary,
};
use std::any::TypeId;
use worth_value::Value;

/// Construct a single contribution from a local field or tuple of fields.
// v2-guard: law-trait
pub trait ReductionLeaf<T>: WorthSummary {
    fn leaf(input: T) -> Self;
    /// Signed reductions support staged reads and nonnegative rules.
    #[doc(hidden)]
    const SIGNED: Option<fn(&Self) -> Option<(u64, i128)>> = None;
}

impl<U: WorthBinaryValue + 'static> ReductionLeaf<i64> for ExactSum<U> {
    fn leaf(input: i64) -> Self {
        Self::of(input)
    }
    const SIGNED: Option<fn(&Self) -> Option<(u64, i128)>> = Some(|s| s.total());
}

/// The group type fixes both the row and the exact address accepted by a read.
// v2-guard: law-trait
pub trait WorthReduction: Sized + 'static {
    type Group: WorthGroup;
    type Input;
    type Summary: ReductionLeaf<Self::Input>;
    const NAME: &'static str;
    const ORDER: &'static [u16];
    const LEAF: &'static [u16];
    #[doc(hidden)]
    fn project(values: &[Value]) -> Result<Self::Summary, Error>;
}

/// The program visits each concrete type once while opening a home.
#[doc(hidden)]
// v2-guard: law-trait
pub trait ReductionRegistry {
    fn register<R: WorthReduction>(&mut self);
}

impl ReductionDecl {
    pub const fn of<R: WorthReduction>() -> Self {
        let bound = worth_value::summary_wire_bound::<R::Summary>();
        assert!(
            R::Summary::MIN_WIRE_BYTES <= bound,
            "summary MAX_WIRE_BYTES is smaller than MIN_WIRE_BYTES"
        );
        Self {
            name: R::NAME,
            group: R::Group::NAME,
            row: &<R::Group as WorthGroup>::Row::ENTITY,
            owner: &<R::Group as WorthGroup>::Owner::ENTITY,
            via: <R::Group as WorthGroup>::Row::VIA,
            keys: match R::Group::GROUP {
                Some(g) => g.fields,
                None => &[],
            },
            order: R::ORDER,
            leaf: R::LEAF,
            fingerprint: R::Summary::FINGERPRINT.wire_tag(),
            signed: R::Summary::SIGNED.is_some(),
            law: ReductionLaw {
                id: TypeId::of::<R>(),
                check: crate::summary::validate_summary::<R::Summary>,
            },
        }
    }
}
