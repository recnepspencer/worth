//! proof-mirror: crates/worth-relational-indexes/src/stock_domains/spatial_box.rs:11-67 sha256:c51e0958f8742faa57639388aff4daeb000cd03d22a85e823cd8f52d74839d70
//! proof-mirror: crates/worth-relational-indexes/src/stock_domains/axis_envelope.rs:158-217 sha256:c5071f9c960b9862985987a43b6bc99a2192b5da5ba1b5dd9b6bea887dcd22b0
//! proof-mirror: crates/worth-relational-indexes/src/stock_domains/axis_envelope.rs:76-152 sha256:29e9d75b1112db74aa123ce859739aa382987000adcf14dfe5e8bbc3e751d84e
//! proof-mirror: crates/worth-relational-indexes/src/stock_domains/axis_envelope.rs:22-49 sha256:ae46731f4131640128a50b6208f5eeda351a49af5515e972ba67d893830c5771

//! `SpatialBox3D` is a commutative monoid whose fold never hides a row.
//!
//! Production orders finite binary64 endpoints totally once signed zero is
//! normalized, so the model places endpoints in `int`. Corners that bound no
//! finite box are `None`. The count is a `u32` that saturates.

use vstd::prelude::*;

verus! {

pub struct Span {
    pub lo: int,
    pub hi: int,
}

pub struct Corners {
    pub x: Span,
    pub y: Span,
    pub z: Span,
}

/// `AxisEnvelope<CanonicalF64, 3>`: `None` is `Empty`.
pub type Envelope = Option<Corners>;

pub struct SpatialBox {
    pub finite: Envelope,
    pub universal: nat,
}

pub open spec fn min(a: int, b: int) -> int {
    if a <= b { a } else { b }
}

pub open spec fn max(a: int, b: int) -> int {
    if a >= b { a } else { b }
}

pub open spec fn hull_span(a: Span, b: Span) -> Span {
    Span { lo: min(a.lo, b.lo), hi: max(a.hi, b.hi) }
}

pub open spec fn hull(a: Envelope, b: Envelope) -> Envelope {
    match (a, b) {
        (None, other) => other,
        (other, None) => other,
        (Some(a), Some(b)) => Some(Corners {
            x: hull_span(a.x, b.x),
            y: hull_span(a.y, b.y),
            z: hull_span(a.z, b.z),
        }),
    }
}

pub open spec fn saturating_add(a: nat, b: nat) -> nat {
    if a + b > u32::MAX { u32::MAX as nat } else { a + b }
}

pub open spec fn empty() -> SpatialBox {
    SpatialBox { finite: None, universal: 0 }
}

pub open spec fn combine(a: SpatialBox, b: SpatialBox) -> SpatialBox {
    SpatialBox {
        finite: hull(a.finite, b.finite),
        universal: saturating_add(a.universal, b.universal),
    }
}

pub open spec fn well_formed(a: SpatialBox) -> bool {
    a.universal <= u32::MAX
}

pub open spec fn valid(a: Span) -> bool {
    a.lo <= a.hi
}

pub open spec fn valid_corners(a: Corners) -> bool {
    valid(a.x) && valid(a.y) && valid(a.z)
}

/// `RangeInclusion::Closed` refuses an invalid span on either side.
pub open spec fn spans_overlap(a: Span, b: Span) -> bool {
    valid(a) && valid(b) && a.lo <= b.hi && b.lo <= a.hi
}

pub open spec fn overlaps(a: Corners, b: Corners) -> bool {
    spans_overlap(a.x, b.x) && spans_overlap(a.y, b.y) && spans_overlap(a.z, b.z)
}

pub open spec fn may_overlap(a: SpatialBox, probe: Corners) -> bool {
    a.universal > 0 || match a.finite {
        None => false,
        Some(finite) => overlaps(finite, probe),
    }
}

/// `SpatialBox3D::enclosing`, where `None` corners are not all finite.
pub open spec fn enclosing(row: Option<Corners>) -> SpatialBox {
    match row {
        Some(corners) if valid_corners(corners) => SpatialBox { finite: Some(corners), universal: 0 },
        _ => SpatialBox { finite: None, universal: 1 },
    }
}

/// A row can touch a probe unless its finite corners are disjoint from it.
pub open spec fn row_may_touch(row: Option<Corners>, probe: Corners) -> bool {
    match row {
        Some(corners) if valid_corners(corners) => overlaps(corners, probe),
        _ => true,
    }
}

pub open spec fn fold(rows: Seq<Option<Corners>>) -> SpatialBox
    decreases rows.len(),
{
    if rows.len() == 0 {
        empty()
    } else {
        combine(fold(rows.drop_last()), enclosing(rows.last()))
    }
}

proof fn combine_is_associative(a: SpatialBox, b: SpatialBox, c: SpatialBox)
    ensures combine(combine(a, b), c) == combine(a, combine(b, c)),
{
}

proof fn combine_is_commutative(a: SpatialBox, b: SpatialBox)
    ensures combine(a, b) == combine(b, a),
{
}

proof fn empty_is_the_identity(a: SpatialBox)
    requires well_formed(a),
    ensures combine(empty(), a) == a, combine(a, empty()) == a,
{
}

proof fn combine_keeps_every_overlap(a: SpatialBox, b: SpatialBox, probe: Corners)
    requires may_overlap(a, probe) || may_overlap(b, probe),
    ensures may_overlap(combine(a, b), probe),
{
}

proof fn enclosing_never_loses_its_row(row: Option<Corners>, probe: Corners)
    requires row_may_touch(row, probe),
    ensures may_overlap(enclosing(row), probe),
{
}

proof fn fold_is_well_formed(rows: Seq<Option<Corners>>)
    ensures well_formed(fold(rows)),
    decreases rows.len(),
{
    if rows.len() > 0 {
        fold_is_well_formed(rows.drop_last());
    }
}

/// Hull completeness: a pruned subtree holds no row the probe can touch.
proof fn fold_never_hides_a_row(rows: Seq<Option<Corners>>, row: int, probe: Corners)
    requires 0 <= row < rows.len(), row_may_touch(rows[row], probe),
    ensures may_overlap(fold(rows), probe),
    decreases rows.len(),
{
    if row == rows.len() - 1 {
        enclosing_never_loses_its_row(rows.last(), probe);
    } else {
        assert(rows.drop_last()[row] == rows[row]);
        fold_never_hides_a_row(rows.drop_last(), row, probe);
    }
    combine_keeps_every_overlap(fold(rows.drop_last()), enclosing(rows.last()), probe);
}

/// Every tree over the same rows in order caches the same root summary, so a
/// warm edit's tree and a cold rebuild's tree cannot disagree.
proof fn fold_splits_anywhere(left: Seq<Option<Corners>>, right: Seq<Option<Corners>>)
    ensures fold(left + right) == combine(fold(left), fold(right)),
    decreases right.len(),
{
    if right.len() == 0 {
        assert(left + right =~= left);
        fold_is_well_formed(left);
        empty_is_the_identity(fold(left));
    } else {
        assert((left + right).drop_last() =~= left + right.drop_last());
        fold_splits_anywhere(left, right.drop_last());
        combine_is_associative(fold(left), fold(right.drop_last()), enclosing(right.last()));
    }
}

/// A curved row never widens or narrows the hull of the finite rows beside it.
proof fn universal_rows_leave_the_hull_alone(a: SpatialBox)
    ensures combine(a, enclosing(None)).finite == a.finite,
{
}

} // verus!
