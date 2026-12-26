use super::{
    CompareOp, Condition, Core, EntityLayout, Error, IndexPlan, Matcher, ParamOp, QueryParam, Value,
};
use crate::schema::Predicate;
use worth_query_decl::IndexProbe;

pub(super) fn fixed(conditions: &[Condition], field: usize) -> Option<&Value> {
    conditions
        .iter()
        .find_map(|(at, op, param)| match (op, param) {
            (ParamOp::Compare(CompareOp::Eq), QueryParam::Scalar(Some(value))) if *at == field => {
                Some(value)
            }
            _ => None,
        })
}

pub(super) fn spatial_index(
    core: &Core,
    layout: &EntityLayout,
    at: usize,
    key: Option<usize>,
) -> Option<(&'static str, IndexPlan)> {
    core.lowered
        .indexes_on(layout.table)
        .find_map(|(name, index)| {
            let IndexPlan::Spatial {
                field, partition, ..
            } = index.plan
            else {
                return None;
            };
            (field == at && partition.map(|p| p.0) == key).then_some((name, index.plan))
        })
}

impl Matcher<'_> {
    pub(super) fn spatial(&self) -> Result<Option<(&'static str, Predicate)>, Error> {
        for (at, op, param) in &self.conditions {
            let (ParamOp::Overlaps { partition }, QueryParam::Scalar(Some(window))) = (op, param)
            else {
                continue;
            };
            let key = partition.map(usize::from);
            let probe = match key {
                Some(field) => {
                    let Some(value) = fixed(&self.conditions, field) else {
                        continue;
                    };
                    IndexProbe::OverlapsIn(value.clone(), window.clone())
                }
                None => IndexProbe::Overlaps(window.clone()),
            };
            if let Some((name, plan)) = spatial_index(self.core, self.layout, *at, key) {
                return Ok(Some((name, Predicate::new(name, plan, &probe)?)));
            }
        }
        Ok(None)
    }
}
