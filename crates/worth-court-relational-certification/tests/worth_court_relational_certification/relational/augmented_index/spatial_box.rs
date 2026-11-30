//! `SpatialBox3D` against the integer model `specs/verus/spatial_box` proves.
use worth_foundational::facade::CanonicalF64;
use worth_relational::facade::indexes::{AxisBounds, AxisEnvelope, SpatialBox3D};

type Corners = ([i64; 3], [i64; 3]);

/// Exhaustive-enough repeatable rows: small integers make touching, nested,
/// degenerate and reversed boxes all common.
struct Rows(u64);
impl Rows {
    fn next(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }

    fn corners(&mut self) -> Corners {
        let at = |rows: &mut Self| rows.next(13) as i64 - 6;
        let min = std::array::from_fn(|_| at(self));
        let max = std::array::from_fn(|axis| {
            let extent = self.next(6) as i64;
            min[axis] + extent - i64::from(self.next(24) == 0) * 6
        });
        (min, max)
    }

    /// A curved or overflowing row has no finite corners.
    fn row(&mut self) -> Option<Corners> {
        (self.next(7) != 0).then(|| self.corners())
    }
}

fn coordinate(at: i64) -> CanonicalF64 {
    CanonicalF64::from_f64(at as f64)
}

fn bounds((min, max): Corners) -> AxisBounds<CanonicalF64, 3> {
    (min.map(coordinate), max.map(coordinate))
}

fn valid((min, max): Corners) -> bool {
    (0..3).all(|axis| min[axis] <= max[axis])
}

fn summary(row: Option<Corners>) -> SpatialBox3D {
    row.map_or(SpatialBox3D::universal(), |corners| {
        SpatialBox3D::enclosing(bounds(corners))
    })
}

fn touches(row: Option<Corners>, probe: Corners) -> bool {
    row.filter(|corners| valid(*corners))
        .is_none_or(|(min, max)| {
            (0..3).all(|axis| min[axis] <= probe.1[axis] && probe.0[axis] <= max[axis])
        })
}

/// The model's fold: the integer hull of finite rows and the count of others.
fn model(rows: &[Option<Corners>]) -> SpatialBox3D {
    let mut hull: Option<Corners> = None;
    let mut universal_count = 0;
    for row in rows {
        match row.filter(|corners| valid(*corners)) {
            None => universal_count += 1,
            Some((min, max)) => {
                hull = Some(hull.map_or((min, max), |(low, high)| {
                    (
                        std::array::from_fn(|axis| low[axis].min(min[axis])),
                        std::array::from_fn(|axis| high[axis].max(max[axis])),
                    )
                }));
            }
        }
    }
    let finite = hull.map_or(AxisEnvelope::Empty, |corners| {
        let (min, max) = bounds(corners);
        AxisEnvelope::NonEmpty { min, max }
    });
    SpatialBox3D {
        finite,
        universal_count,
    }
}

fn balanced(rows: &[Option<Corners>]) -> SpatialBox3D {
    match rows {
        [] => SpatialBox3D::empty(),
        [row] => summary(*row),
        rows => {
            let (left, right) = rows.split_at(rows.len() / 2);
            balanced(left).combine(balanced(right))
        }
    }
}

#[test]
fn spatial_boxes_form_the_proved_commutative_monoid() {
    let mut rows = Rows(0x2545_f491_4f6c_dd1d);
    for _ in 0..4_000 {
        let [a, b, c] = std::array::from_fn(|_| {
            let count = rows.next(4);
            let rows: Vec<_> = (0..count).map(|_| rows.row()).collect();
            balanced(&rows)
        });
        assert_eq!(a.combine(b).combine(c), a.combine(b.combine(c)));
        assert_eq!(a.combine(b), b.combine(a));
        assert_eq!(a.combine(SpatialBox3D::empty()), a);
        assert_eq!(SpatialBox3D::empty().combine(a), a);
    }
}

#[test]
fn every_tree_over_the_same_rows_matches_the_model_and_hides_no_touching_row() {
    let mut rows = Rows(0x9e37_79b9_7f4a_7c15);
    let (mut pruned, mut kept) = (0, 0);
    for _ in 0..600 {
        let count = rows.next(9);
        let members: Vec<_> = (0..count).map(|_| rows.row()).collect();
        let expected = model(&members);
        assert_eq!(balanced(&members), expected);
        let left_deep = members.iter().fold(SpatialBox3D::empty(), |fold, row| {
            fold.combine(summary(*row))
        });
        assert_eq!(left_deep, expected);
        for _ in 0..20 {
            let probe = loop {
                let probe = rows.corners();
                if valid(probe) {
                    break probe;
                }
            };
            let reaches = expected.may_overlap(bounds(probe));
            if members.iter().any(|row| touches(*row, probe)) {
                kept += 1;
                assert!(reaches, "{members:?} hid a row from {probe:?}");
            } else if !reaches {
                pruned += 1;
            }
        }
    }
    assert!(pruned > 500 && kept > 500, "{pruned} pruned, {kept} kept");
}

#[test]
fn unbounded_corners_are_universal_and_the_count_never_wraps_to_prunable() {
    let one = coordinate(1);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let bad = CanonicalF64::from_f64(bad);
        assert_eq!(
            SpatialBox3D::enclosing(([one; 3], [one, bad, one])),
            SpatialBox3D::universal()
        );
    }
    assert_eq!(
        SpatialBox3D::enclosing(bounds(([2; 3], [1; 3]))),
        SpatialBox3D::universal()
    );
    let full = SpatialBox3D {
        universal_count: u32::MAX,
        ..SpatialBox3D::empty()
    };
    assert_eq!(full.combine(SpatialBox3D::universal()), full);
    assert!(full.may_overlap(bounds(([0; 3], [0; 3]))));
    // A flat box is closed: it meets the probe it only touches.
    let flat = SpatialBox3D::enclosing(bounds(([0, 0, 0], [4, 4, 0])));
    assert!(flat.may_overlap(bounds(([4, 4, 0], [9, 9, 9]))));
    assert!(!flat.may_overlap(bounds(([5, 4, 0], [9, 9, 9]))));
}
