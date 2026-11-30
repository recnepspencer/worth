//! Exact edge-against-box tests, independent of the boxes the indexes prune by.
use super::schema::{EdgeBounds, EdgeStop, EdgeView, SpatialSchema};
use worth_query_decl::facade::application_query::ApplicationManagedIndexBinding;
use worth_query_host::facade::{
    ordered_index::{
        read_ordered_field, WorthQueryBox3DF64, WorthQueryBox3DProbe, WorthQueryOrderedKeyField,
        WorthQueryStockIndexDenial,
    },
    primary_graph::{WorthQueryManagedIndexControl, WorthQueryManagedIndexSourceRow},
};

pub type Corners = ([f64; 3], [f64; 3]);

/// One edge read from its genuine Source row.
pub struct Shape {
    pub corners: Corners,
    pub radius: Option<f64>,
}

pub fn read_shape<I, D>(
    row: &WorthQueryManagedIndexSourceRow<'_, SpatialSchema, I>,
    control: &WorthQueryManagedIndexControl<'_>,
) -> Result<Shape, EdgeStop<D>>
where
    I: ApplicationManagedIndexBinding<
        SpatialSchema,
        SourceBinding = super::schema::ReadEdgesBinding,
    >,
{
    Ok(Shape {
        corners: (
            [
                read_ordered_field(row, EdgeView::min_x(), control)?.as_f64(),
                read_ordered_field(row, EdgeView::min_y(), control)?.as_f64(),
                read_ordered_field(row, EdgeView::min_z(), control)?.as_f64(),
            ],
            [
                read_ordered_field(row, EdgeView::max_x(), control)?.as_f64(),
                read_ordered_field(row, EdgeView::max_y(), control)?.as_f64(),
                read_ordered_field(row, EdgeView::max_z(), control)?.as_f64(),
            ],
        ),
        radius: EdgeView::radius()
            .read_key(row, control)?
            .map(|radius| radius.as_f64()),
    })
}

pub fn region(probe: &WorthQueryBox3DF64) -> Corners {
    let (min, max) = probe.box_3d_bounds();
    (min.map(|c| c.as_f64()), max.map(|c| c.as_f64()))
}

/// Clip the straight edge against each slab of the closed box.
pub fn straight_touches((start, end): Corners, (min, max): Corners) -> bool {
    let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
    for axis in 0..3 {
        let run = end[axis] - start[axis];
        if run == 0.0 {
            if start[axis] < min[axis] || start[axis] > max[axis] {
                return false;
            }
            continue;
        }
        let (a, b) = (
            (min[axis] - start[axis]) / run,
            (max[axis] - start[axis]) / run,
        );
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    enter <= leave
}

/// Whether the ball a curved edge stays within reaches the closed box.
pub fn curve_touches(center: [f64; 3], radius: f64, (min, max): Corners) -> bool {
    let distance: f64 = (0..3)
        .map(|axis| (center[axis].clamp(min[axis], max[axis]) - center[axis]).powi(2))
        .sum();
    distance <= radius * radius
}

pub fn touches(shape: &Shape, region: Corners) -> bool {
    match shape.radius {
        Some(radius) => curve_touches(shape.corners.0, radius, region),
        None => straight_touches(shape.corners, region),
    }
}

/// The stock box index's row refinement.
pub fn refine_straight(
    row: WorthQueryManagedIndexSourceRow<'_, SpatialSchema, EdgeBounds>,
    probe: &WorthQueryBox3DF64,
    control: &WorthQueryManagedIndexControl<'_>,
) -> Result<bool, EdgeStop<WorthQueryStockIndexDenial>> {
    let shape = read_shape(&row, control)?;
    control.checkpoint(3)?;
    Ok(shape.radius.is_none() && straight_touches(shape.corners, region(probe)))
}
