//! Canonical box unions and their conservative coalescing.
//!
//! Coalescing repeatedly replaces the nearest pair of boxes by its hull
//! until at most the limit remain. Nearness is the largest axis gap, then
//! the hull's edge sum, then the pair's positions in the canonical order.
//! The input is canonical first, so the result depends only on the set of
//! boxes. Every input box lies inside some output box, and distant clusters
//! stay apart as long as nearer pairs remain.
use super::extent::Bounds;
use std::cmp::Ordering;

type Region = ([f64; 3], [f64; 3]);
type Cost = (f64, f64);

/// Normalize signed zeros, then sort and remove duplicates.
pub(super) fn canonical(boxes: &mut Vec<Region>) {
    for (min, max) in boxes.iter_mut() {
        for x in min.iter_mut().chain(max) {
            // Canonicalize -0.0 before choosing a duplicate to keep.
            *x += 0.0;
        }
    }
    boxes.sort_unstable_by_key(|&(min, max)| Bounds::spatial(None, min, max));
    boxes.dedup();
}

/// Merge canonical, valid boxes until at most `limit` remain, then
/// restore the canonical order.
pub(super) fn coalesce(boxes: &mut Vec<Region>, limit: usize) {
    if boxes.len() <= limit {
        return;
    }
    let mut live: Vec<Option<Region>> = boxes.drain(..).map(Some).collect();
    let mut nearest: Vec<Option<(Cost, usize)>> =
        (0..live.len()).map(|i| nearest_to(&live, i)).collect();
    let mut count = live.len();
    while count > limit {
        let Some((_, i, j)) = nearest
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.map(|(c, j)| (c, i.min(j), i.max(j))))
            .min_by(|a, b| order(a.0, b.0).then((a.1, a.2).cmp(&(b.1, b.2))))
        else {
            break;
        };
        let region = |k: usize| live.get(k).copied().flatten();
        let (Some(a), Some(b)) = (region(i), region(j)) else {
            break;
        };
        let merged = hull(a, b);
        if let Some(kept) = live.get_mut(i) {
            *kept = Some(merged);
        }
        if let Some(gone) = live.get_mut(j) {
            *gone = None;
        }
        count -= 1;
        // Only a box whose partner left must rescan; others compare the hull.
        nearest = (nearest.iter().enumerate())
            .map(|(m, &known)| {
                let other = live.get(m).copied().flatten()?;
                match known {
                    _ if m == i => nearest_to(&live, m),
                    Some((c, n)) if n != i && n != j => {
                        let candidate = (cost(other, merged), i);
                        Some(if better(candidate, (c, n)) {
                            candidate
                        } else {
                            (c, n)
                        })
                    }
                    _ => nearest_to(&live, m),
                }
            })
            .collect();
    }
    boxes.extend(live.into_iter().flatten());
    canonical(boxes);
}

fn nearest_to(live: &[Option<Region>], i: usize) -> Option<(Cost, usize)> {
    let a = live.get(i).copied().flatten()?;
    let mut best: Option<(Cost, usize)> = None;
    for (j, b) in live.iter().enumerate() {
        if let Some(b) = b.filter(|_| j != i) {
            let candidate = (cost(a, b), j);
            if best.is_none_or(|known| better(candidate, known)) {
                best = Some(candidate);
            }
        }
    }
    best
}

fn better((c, i): (Cost, usize), (d, j): (Cost, usize)) -> bool {
    order(c, d).then(i.cmp(&j)) == Ordering::Less
}

fn order((g, s): Cost, (h, t): Cost) -> Ordering {
    g.total_cmp(&h).then(s.total_cmp(&t))
}

fn hull((a, b): Region, (c, d): Region) -> Region {
    let pick = |x: [f64; 3], y: [f64; 3], f: fn(f64, f64) -> f64| {
        let mut out = x;
        for (o, v) in out.iter_mut().zip(y) {
            *o = f(*o, v);
        }
        out
    };
    (pick(a, c, f64::min), pick(b, d, f64::max))
}

fn cost(a: Region, b: Region) -> Cost {
    let axes = |r: Region| r.0.into_iter().zip(r.1);
    let gap = axes(a)
        .zip(axes(b))
        .map(|((l, h), (m, k))| (l - k).max(m - h).max(0.0))
        .fold(0.0, f64::max);
    let edges = axes(hull(a, b)).map(|(l, h)| h - l).sum();
    (gap, edges)
}
