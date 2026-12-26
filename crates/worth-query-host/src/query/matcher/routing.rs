//! Choose a necessary condition, never a substitute for full admission.
use super::{
    spatial::fixed, CompareOp, Condition, Core, EntityLayout, Error, IndexPlan, ParamOp,
    QueryParam, Value,
};
use std::ops::Bound;
use worth_authz::FieldPolicy;
use worth_relational::Selector;
use worth_value::KeyRange;

#[derive(PartialOrd, Ord, PartialEq, Eq)]
enum Priority {
    Partitioned,
    Equality,
    Box,
    Closed,
    Open,
}

pub(super) fn choose(
    core: &Core,
    layout: &EntityLayout,
    conditions: &[Condition],
) -> Result<Option<Selector>, Error> {
    let open = |field: usize| {
        layout
            .fields
            .get(field)
            .is_some_and(|f| f.shape().policy() == FieldPolicy::Open)
    };
    let mut best = None;
    for (at, op, param) in conditions {
        if !open(*at) {
            continue;
        }
        let candidate = match op {
            ParamOp::Overlaps { partition } => {
                let QueryParam::Scalar(Some(window)) = param else {
                    continue;
                };
                let key = partition.map(usize::from);
                let partition = key
                    .filter(|i| open(*i))
                    .and_then(|i| fixed(conditions, i))
                    .and_then(Value::ordered_key);
                let Some((_, IndexPlan::Spatial { aspect, axes, .. })) =
                    super::spatial::spatial_index(core, layout, *at, key)
                else {
                    continue;
                };
                let Some((lo, hi)) = crate::schema::bounds(window, axes) else {
                    continue;
                };
                let priority = if partition.is_some() {
                    Priority::Partitioned
                } else {
                    Priority::Box
                };
                (
                    priority,
                    Selector::Area {
                        aspect,
                        partition,
                        corners: (lo.map(f64::to_bits), hi.map(f64::to_bits)),
                    },
                )
            }
            ParamOp::Compare(CompareOp::Ne) => continue,
            ParamOp::Compare(op) => {
                // Additive sets store one cell value per member. No single
                // member is the encoded set used by query equality.
                let slot = layout.slot(*at)?;
                if slot.members.is_some() {
                    continue;
                }
                let Some((priority, ranges)) = keys(*op, param, *at, conditions) else {
                    continue;
                };
                (
                    priority,
                    Selector::Keys {
                        aspect: slot.aspect,
                        field: 0,
                        ranges,
                    },
                )
            }
        };
        if best
            .as_ref()
            .is_none_or(|(priority, _)| candidate.0 < *priority)
        {
            best = Some(candidate);
        }
    }
    Ok(best.map(|(_, selector)| selector))
}

fn keys(
    op: CompareOp,
    param: &QueryParam,
    field: usize,
    conditions: &[Condition],
) -> Option<(Priority, Vec<KeyRange>)> {
    if op == CompareOp::Eq {
        let point = |v: &Value| KeyRange::of(&(v.clone()..=v.clone()));
        let ranges = match param {
            QueryParam::Scalar(Some(value)) => vec![point(value)?],
            QueryParam::In(values) if values.len() > 64 => vec![KeyRange::of(
                &(values.first()?.clone()..=values.last()?.clone()),
            )?],
            QueryParam::In(values) if !values.is_empty() => {
                values.iter().map(point).collect::<Option<_>>()?
            }
            QueryParam::Scalar(None) | QueryParam::In(_) => return None,
        };
        return Some((Priority::Equality, ranges));
    }
    let bounds = ranges_on(field, conditions)?;
    let [(low, high)] = bounds.as_slice() else {
        return None;
    };
    let priority = if matches!(low, Bound::Unbounded) || matches!(high, Bound::Unbounded) {
        Priority::Open
    } else {
        Priority::Closed
    };
    Some((priority, vec![KeyRange::of(bounds.first()?)?]))
}

/// The range of `field`'s values the conditions confine every admitted
/// row to, when one of them bounds it on either side: an equality on
/// both, an order comparison on its side, a prefix from the prefix to the
/// first text past every text it begins. Every admitted row lies in it;
/// the conditions still decide each row.
pub(super) fn ranges_on(
    field: usize,
    conditions: &[Condition],
) -> Option<Vec<(Bound<Value>, Bound<Value>)>> {
    let mut range = (Bound::Unbounded, Bound::Unbounded);
    for (_, op, value) in conditions.iter().filter(|(f, _, _)| *f == field) {
        let ParamOp::Compare(op) = op else { continue };
        let value = match value {
            QueryParam::Scalar(Some(v)) => v,
            QueryParam::Scalar(None) => continue,
            QueryParam::In(values) => {
                return Some(
                    values
                        .iter()
                        .map(|v| (Bound::Included(v.clone()), Bound::Included(v.clone())))
                        .collect(),
                )
            }
        };
        let (low, high) = match op {
            CompareOp::Eq => (Bound::Included(value), Bound::Included(value)),
            CompareOp::Gt => (Bound::Excluded(value), Bound::Unbounded),
            CompareOp::Ge => (Bound::Included(value), Bound::Unbounded),
            CompareOp::Lt => (Bound::Unbounded, Bound::Excluded(value)),
            CompareOp::Le => (Bound::Unbounded, Bound::Included(value)),
            CompareOp::StartsWith => (Bound::Included(value), Bound::Unbounded),
            CompareOp::Ne => continue,
        };
        if let Bound::Unbounded = range.0 {
            range.0 = low.cloned();
        }
        if let Bound::Unbounded = range.1 {
            range.1 = match (op, value) {
                (CompareOp::StartsWith, Value::Text(prefix)) => past_prefix(prefix),
                _ => high.cloned(),
            };
        }
    }
    match range {
        (Bound::Unbounded, Bound::Unbounded) => None,
        bounded => Some(vec![bounded]),
    }
}

/// The least text past every text that begins with `prefix`: the prefix
/// with its last character that has a successor moved to it, the rest
/// dropped; unbounded when no character has one (every one is
/// `char::MAX`), so every text from the prefix on begins with it.
fn past_prefix(prefix: &str) -> Bound<Value> {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        let next =
            (u32::from(last).saturating_add(1)..=u32::from(char::MAX)).find_map(char::from_u32);
        if let Some(next) = next {
            chars.push(next);
            return Bound::Excluded(Value::text(chars.into_iter().collect::<String>()));
        }
    }
    Bound::Unbounded
}
