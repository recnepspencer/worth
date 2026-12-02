//! Paints the multi-lane commit graph: colored lane rails, fork-out curves
//! from a branch's first commit into its base, 2-parent merge-in curves,
//! dashed `… earlier` tails past the loaded window, and commit dots.
use spenstar_ui::egui::epaint::CubicBezierShape;
use spenstar_ui::egui::{Color32, Painter, Pos2, Shape, Stroke};

use super::super::chrome::BACKGROUND;
use crate::capture::branches::{BranchGraph, GraphCommitRow};

/// Height of one commit row; rows sit flush so curves span exactly one row.
pub const ROW_H: f32 = 28.;
const LANE_W: f32 = 16.;
const PAD: f32 = 11.;

const LANES: [Color32; 6] = [
    Color32::from_rgb(0x3B, 0x82, 0xF6),
    Color32::from_rgb(0xF5, 0x9E, 0x0B),
    Color32::from_rgb(0x10, 0xB9, 0x81),
    Color32::from_rgb(0xA8, 0x55, 0xF7),
    Color32::from_rgb(0xEC, 0x48, 0x99),
    Color32::from_rgb(0x06, 0xB6, 0xD4),
];

/// Blue for the serving lane 0, then amber, emerald, purple, pink, cyan.
pub fn lane_color(lane: usize) -> Color32 {
    LANES[lane % LANES.len()]
}

/// The width the graph column needs for `lanes` lanes.
pub fn graph_width(lanes: usize) -> f32 {
    PAD * 2. + LANE_W * lanes.saturating_sub(1) as f32
}

/// Where each row was laid out: the graph column's left edge, each row's
/// center y, and the y the dashed tails run to.
pub struct Placed {
    pub left: f32,
    pub ys: Vec<f32>,
    pub bottom: f32,
}

impl Placed {
    fn at(&self, index: usize, lane: usize) -> Pos2 {
        Pos2::new(self.left + PAD + lane as f32 * LANE_W, self.ys[index])
    }
}

/// Every edge first, then every dot above them.
pub fn paint(painter: &Painter, graph: &BranchGraph, placed: &Placed) {
    for (index, row) in graph.rows.iter().enumerate() {
        for (nth, parent) in row.parents.iter().enumerate() {
            edge(painter, graph, placed, (index, row), (nth, *parent));
        }
    }
    for (index, row) in graph.rows.iter().enumerate() {
        dot(painter, row, placed.at(index, row.lane));
    }
}

/// The `nth` parent's edge. Only the mainline (first) parent past the loaded
/// window dangles: a merged-in branch that is not on show draws nothing, never
/// a dashed tail over the merging lane's solid rail.
fn edge(
    painter: &Painter,
    graph: &BranchGraph,
    placed: &Placed,
    child: (usize, &GraphCommitRow),
    (nth, parent): (usize, u64),
) {
    let (index, row) = child;
    let from = placed.at(index, row.lane);
    let Some(parent_index) = graph.row_of(parent) else {
        if nth > 0 {
            return;
        }
        let tail = Pos2::new(from.x, placed.bottom);
        let stroke = Stroke::new(1.5, lane_color(row.lane).gamma_multiply(0.55));
        painter.extend(Shape::dashed_line(&[from, tail], stroke, 3., 3.));
        return;
    };
    let parent_lane = graph.rows[parent_index].lane;
    let to = placed.at(parent_index, parent_lane);
    let stroke = Stroke::new(2., lane_color(row.lane.max(parent_lane)));
    if row.lane == parent_lane {
        painter.line_segment([from, to], stroke);
    } else if row.lane > parent_lane {
        // Fork-out: down the branch's lane, curving into its base on the last row.
        let bend = Pos2::new(from.x, (to.y - ROW_H).max(from.y));
        painter.line_segment([from, bend], stroke);
        curve(painter, bend, to, stroke);
    } else {
        // Merge-in: curving out to the merged lane, then down to its commit.
        let bend = Pos2::new(to.x, (from.y + ROW_H).min(to.y));
        curve(painter, from, bend, stroke);
        painter.line_segment([bend, to], stroke);
    }
}

/// An S-curve from `a` to `b`, vertical at both ends.
fn curve(painter: &Painter, a: Pos2, b: Pos2, stroke: Stroke) {
    let mid = (a.y + b.y) / 2.;
    let points = [a, Pos2::new(a.x, mid), Pos2::new(b.x, mid), b];
    let shape = CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, stroke);
    painter.add(shape);
}

/// A filled dot for a branch head, a double ring for a fork base, a ring
/// for any other commit.
fn dot(painter: &Painter, row: &GraphCommitRow, at: Pos2) {
    let color = lane_color(row.lane);
    if row.is_fork_base {
        painter.circle(at, 7., BACKGROUND, Stroke::new(1.5, color));
        painter.circle_filled(at, 3.5, color);
    } else if !row.branch_tips.is_empty() {
        painter.circle(at, 5.5, color, Stroke::new(2., BACKGROUND));
    } else {
        painter.circle(at, 4.5, BACKGROUND, Stroke::new(2., color));
    }
}
