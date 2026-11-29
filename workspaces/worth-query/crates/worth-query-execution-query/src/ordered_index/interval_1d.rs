//! Stock checked 1D interval-overlap managed-index adapter built on
//! [`WorthQueryOrderedIndexAdapter`].
//!
//! Either endpoint may be an Optional field: a row with an absent endpoint is
//! sparse (see [`WorthQueryOrderedKeyField`]).
use super::box_nd::impl_box_domain;
use super::probes::WorthQueryInterval1DProbe;
use super::WorthQueryOrderedIndexAdapter;
use super::{WorthQueryAxisEnvelope, WorthQueryOrderedCoord, WorthQueryRangeInclusion};
use std::marker::PhantomData;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_relational::facade::indexes::AxisBoxDomain;

/// Fixed-size `Copy` associative 1D interval envelope summary.
pub type WorthQueryInterval1DEnvelope<C> = WorthQueryAxisEnvelope<C, 1>;

/// Stock checked 1D interval domain over declared Required or Optional
/// `(start, end)` fields of `i64`, `u64`, `CanonicalDate`, `CanonicalTimestamp`,
/// or `CanonicalF64`.
pub struct WorthQueryInterval1DDomain<S, I, Start, End, C>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    C: WorthQueryOrderedCoord,
{
    start: Start,
    end: End,
    bounds: AxisBoxDomain<C, 1>,
    _marker: PhantomData<fn() -> (S, I, C)>,
}

/// Stock checked 1D interval-overlap managed-index provider with optional inverse watch routing.
pub type WorthQueryInterval1DIndex<S, I, Start, End, C> =
    WorthQueryOrderedIndexAdapter<WorthQueryInterval1DDomain<S, I, Start, End, C>>;

impl<S, I, Start, End, C> WorthQueryInterval1DIndex<S, I, Start, End, C>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    C: WorthQueryOrderedCoord,
{
    /// Half-open `[start, end)` interval index (valid iff `start < end`).
    pub const fn half_open(start: Start, end: End) -> Self {
        Self::new_with_inclusion(start, end, WorthQueryRangeInclusion::HalfOpen)
    }

    /// Closed `[start, end]` interval index (valid iff `start <= end`).
    pub const fn closed(start: Start, end: End) -> Self {
        Self::new_with_inclusion(start, end, WorthQueryRangeInclusion::Closed)
    }

    /// Interval index with explicit [`WorthQueryRangeInclusion`].
    pub const fn new_with_inclusion(
        start: Start,
        end: End,
        inclusion: WorthQueryRangeInclusion,
    ) -> Self {
        WorthQueryOrderedIndexAdapter::new(WorthQueryInterval1DDomain {
            start,
            end,
            bounds: AxisBoxDomain::new(inclusion),
            _marker: PhantomData,
        })
    }
}

fn probe_bounds<C: WorthQueryOrderedCoord>(
    probe: &impl WorthQueryInterval1DProbe<C>,
) -> ([C; 1], [C; 1]) {
    let (lo, hi) = probe.interval_1d_bounds();
    ([lo], [hi])
}

impl_box_domain!(
    WorthQueryInterval1DDomain,
    WorthQueryInterval1DProbe,
    probe_bounds,
    1,
    [(Start, start)],
    [(End, end)]
);
