//! Record images for a virtual base. Conflicting columns keep their alternative
//! values independently, so a conflict cannot discard a disjoint change.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::AspectValue;
use worth_merge_algebra::reconciler::{
    reconcile_field, CustomPolicyLaws, FieldOutcome, MergePolicy,
};
use worth_relational::facade::identity::KindId;

use super::{Commit, Denial, RecursiveBase, RetainedMergeBases, Step, MAX_FRONTIER};
use crate::domain_computation::primary_graph::product_operation::branch_merge::{
    field_merge::images,
    policies::{ColumnPolicy, FieldRef, WorthQueryComparedValues},
    records::{EntityState, Fields, RelationState},
};

/// Independent alternatives are packed into rows for the existing three-way
/// reconciler. This uses at most the greatest number of alternatives at any
/// one field, since no caller interprets two alternatives as a recorded row.
pub(in super::super) struct SynthesizedRecord<R>(pub(super) Vec<Option<R>>);

impl<R: VirtualRecord> SynthesizedRecord<R> {
    pub(in super::super) fn rows(self) -> Vec<Option<R>> {
        self.0
    }

    pub(in super::super) fn is_disputed(&self) -> bool {
        self.0.len() > 1
    }

    pub(in super::super) fn agreed_resolution(&mut self, [left, right]: [Option<R>; 2]) {
        if self.0.len() == 1 {
            return;
        }
        // A common resolution at the crossing becomes the comparison value
        // only where the synthesized history was ambiguous.
        if left == right && (left.is_none() || self.0.iter().any(Option::is_none)) {
            self.0 = vec![left];
        } else if let (Some(left), Some(right)) = (left, right)
            && self.0.iter().all(Option::is_some)
        {
            self.agree_fields(&left, &right);
        }
    }

    fn agree_fields(&mut self, left: &R, right: &R) {
        let first = self.0[0].as_ref().expect("live alternatives");
        let fields = self.0.iter().flatten().flat_map(|row| row.fields().keys());
        let disputed = fields
            .chain(left.fields().keys())
            .chain(right.fields().keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|&key| {
                left.fields().get(key) == right.fields().get(key)
                    && self
                        .0
                        .iter()
                        .flatten()
                        .any(|row| row.fields().get(key) != first.fields().get(key))
            })
            .map(|key| (key.clone(), left.fields().get(key).cloned()))
            .collect::<Vec<_>>();
        let shape = (left.shape() == right.shape()
            && self
                .0
                .iter()
                .flatten()
                .any(|row| row.shape() != first.shape()))
        .then(|| left.shape());
        for row in self.0.iter_mut().flatten() {
            for (key, value) in &disputed {
                if let Some(value) = value {
                    row.fields_mut().insert(key.clone(), value.clone());
                } else {
                    row.fields_mut().remove(key);
                }
            }
            if let Some(shape) = &shape {
                row.with_shape(shape);
            }
        }
        self.0.dedup();
    }
}

impl RecursiveBase {
    pub(in super::super) fn record<R: VirtualRecord>(
        &self,
        actual: &RetainedMergeBases,
        read: impl Fn(&Commit) -> Result<Option<R>, Denial>,
        policy: impl Fn(KindId, &FieldRef) -> ColumnPolicy,
    ) -> Result<SynthesizedRecord<R>, Denial> {
        let mut images = Vec::<Vec<Option<R>>>::with_capacity(self.steps.len());
        for step in &self.steps {
            let next = match *step {
                Step::Retained(at) => vec![read(at.commit(actual, &self.lookups))?],
                Step::Merge { left, right, base } => {
                    merge(&images[base], &images[left], &images[right], &policy)?
                }
            };
            images.push(next);
        }
        Ok(SynthesizedRecord(
            images.pop().expect("a criss-cross has a base"),
        ))
    }
}

fn merge<R: VirtualRecord>(
    base: &[Option<R>],
    left: &[Option<R>],
    right: &[Option<R>],
    policy: &impl Fn(KindId, &FieldRef) -> ColumnPolicy,
) -> Result<Vec<Option<R>>, Denial> {
    if left.iter().chain(right).any(Option::is_none) {
        return alternatives(base, left, right, choose);
    }
    let shape = |rows: &[Option<R>]| {
        rows.iter()
            .map(|row| row.as_ref().map(R::shape))
            .collect::<Vec<_>>()
    };
    let shapes = alternatives(&shape(base), &shape(left), &shape(right), choose)?;
    let keys = [base, left, right]
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|row| row.fields().keys())
        .collect::<BTreeSet<_>>();
    let template = left[0].as_ref().expect("both sides live");
    let mut fields = BTreeMap::new();
    for key in keys {
        let values = |rows: &[Option<R>]| {
            rows.iter()
                .map(|row| row.as_ref().and_then(|row| row.fields().get(key)).cloned())
                .collect::<Vec<_>>()
        };
        let policy = policy(template.kind(), key);
        let values = alternatives(
            &values(base),
            &values(left),
            &values(right),
            |base, left, right| field(policy, base, left, right),
        )?;
        fields.insert(key, values);
    }
    let width = shapes
        .len()
        .max(fields.values().map(Vec::len).max().unwrap_or(1));
    let mut result = Vec::with_capacity(width);
    for index in 0..width {
        let mut row = template.clone();
        row.with_shape(
            shapes
                .get(index)
                .unwrap_or(&shapes[0])
                .as_ref()
                .expect("both sides live"),
        );
        *row.fields_mut() = fields
            .iter()
            .filter_map(|(key, values)| {
                values
                    .get(index)
                    .unwrap_or(&values[0])
                    .clone()
                    .map(|value| ((*key).clone(), value))
            })
            .collect();
        result.push(Some(row));
    }
    Ok(result)
}

/// Keep the results of all possible comparisons. An undecidable comparison
/// keeps both operands, preserving the values available for later review.
fn alternatives<T: Clone + Eq>(
    base: &[T],
    left: &[T],
    right: &[T],
    select: impl Fn(&T, &T, &T) -> Result<Option<T>, Denial>,
) -> Result<Vec<T>, Denial> {
    let bases = distinct(base);
    let right = distinct(right);
    let mut outcomes = Vec::new();
    for left in distinct(left) {
        for &right in &right {
            for base in &bases {
                match select(base, left, right)? {
                    Some(value) => note(&mut outcomes, &value)?,
                    None => {
                        note(&mut outcomes, left)?;
                        note(&mut outcomes, right)?;
                    }
                }
            }
        }
    }
    Ok(outcomes)
}

fn distinct<T: Eq>(values: &[T]) -> Vec<&T> {
    let mut distinct = Vec::new();
    for value in values {
        if !distinct.contains(&value) {
            distinct.push(value);
        }
    }
    distinct
}

fn note<T: Clone + Eq>(outcomes: &mut Vec<T>, value: &T) -> Result<(), Denial> {
    if !outcomes.contains(value) {
        if outcomes.len() == MAX_FRONTIER {
            return Err(Denial::WalkBudgetExhausted);
        }
        outcomes.push(value.clone());
    }
    Ok(())
}

fn choose<T: Clone + Eq>(base: &T, left: &T, right: &T) -> Result<Option<T>, Denial> {
    Ok(if left == right || right == base {
        Some(left.clone())
    } else if left == base {
        Some(right.clone())
    } else {
        None
    })
}

fn field(
    policy: ColumnPolicy,
    base: &Option<AspectValue>,
    left: &Option<AspectValue>,
    right: &Option<AspectValue>,
) -> Result<Option<Option<AspectValue>>, Denial> {
    if policy.policy == MergePolicy::MonotonicCounter {
        // Counter values are reconciled from recorded event origins at the
        // outer merge. Carry the recorded alternatives here.
        return Ok(None);
    }
    let values = WorthQueryComparedValues {
        base: base.as_ref(),
        target: left.as_ref(),
        source: right.as_ref(),
    };
    let directional = policy.policy == MergePolicy::Custom(CustomPolicyLaws::TargetBiased);
    // An inner comparison has no actual target branch. Retain both values
    // when a directional policy depends on which operand happens to be left.
    let comparison = if directional {
        MergePolicy::Custom(CustomPolicyLaws::Symmetric)
    } else {
        policy.policy
    };
    match reconcile_field(comparison, &images(values, policy)) {
        FieldOutcome::Target => Ok(Some(left.clone())),
        FieldOutcome::Source => Ok(Some(right.clone())),
        FieldOutcome::BothModified => Ok(None),
        FieldOutcome::AsymmetricComparator if directional => Ok(None),
        FieldOutcome::AsymmetricComparator => Err(Denial::AsymmetricComparator {
            policy: policy.comparator.expect("a comparator answered").0,
        }),
        _ => unreachable!("a virtual column is a scalar"),
    }
}

pub(in super::super) trait VirtualRecord: Clone + Eq {
    type Shape: Clone + Eq;
    fn kind(&self) -> KindId;
    fn shape(&self) -> Self::Shape;
    fn with_shape(&mut self, shape: &Self::Shape);
    fn fields(&self) -> &Fields;
    fn fields_mut(&mut self) -> &mut Fields;
}

impl VirtualRecord for EntityState {
    type Shape = ();

    fn kind(&self) -> KindId {
        self.kind
    }
    fn shape(&self) {}
    fn with_shape(&mut self, _: &()) {}
    fn fields(&self) -> &Fields {
        &self.fields
    }
    fn fields_mut(&mut self) -> &mut Fields {
        &mut self.fields
    }
}

impl VirtualRecord for RelationState {
    type Shape = (
        worth_relational::facade::identity::EntityId,
        worth_relational::facade::identity::EntityId,
    );

    fn kind(&self) -> KindId {
        self.kind
    }
    fn shape(&self) -> Self::Shape {
        (self.from, self.to)
    }
    fn with_shape(&mut self, &(from, to): &Self::Shape) {
        (self.from, self.to) = (from, to);
    }
    fn fields(&self) -> &Fields {
        &self.fields
    }
    fn fields_mut(&mut self) -> &mut Fields {
        &mut self.fields
    }
}
