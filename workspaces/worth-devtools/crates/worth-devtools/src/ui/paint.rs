//! Arrows between boxed graph nodes, shared by the schema and ego graphs.
use spenstar_ui::egui::{Painter, Pos2, Stroke, Vec2};

const HEAD_LENGTH: f32 = 8.;
const HEAD_HALF_WIDTH: f32 = 4.;
/// Space left between an arrow's tip and the box it points at.
const GAP: f32 = 2.;

/// An arrow from the border of the `half`-sized box centered on `from` to
/// the border of the one centered on `to`, with a fixed-size head. Returns
/// the drawn shaft's midpoint, where its label belongs.
pub fn arrow_between(painter: &Painter, from: Pos2, to: Pos2, half: Vec2, stroke: Stroke) -> Pos2 {
    let direction = (to - from).normalized();
    let reach = box_reach(direction, half);
    let start = from + direction * reach;
    let end = to - direction * (reach + GAP);
    painter.line_segment([start, end], stroke);
    let back = -direction * HEAD_LENGTH;
    let side = direction.rot90() * HEAD_HALF_WIDTH;
    painter.line_segment([end, end + back + side], stroke);
    painter.line_segment([end, end + back - side], stroke);
    start + (end - start) * 0.5
}

/// How far a ray from a box's center travels along `direction` to its border.
fn box_reach(direction: Vec2, half: Vec2) -> f32 {
    let along = |extent: f32, component: f32| match component.abs() > f32::EPSILON {
        true => extent / component.abs(),
        false => f32::INFINITY,
    };
    along(half.x, direction.x).min(along(half.y, direction.y))
}
