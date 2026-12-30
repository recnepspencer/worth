//! Canonical dispatch order inside a wave. Only ranked nodes need a rank lookup.
use super::{DerivedState, OrderKey, Visible};
use crate::{
    indexes::rank_of,
    rows::RowSpace,
    schema::{DerivedDecl, Order, Schema},
    Error,
};
use worth_id::EntityId;
use worth_signal::NodeId;

pub(crate) fn order_in_target(
    schema: &Schema,
    rows: &RowSpace,
    decl: &DerivedDecl,
    target: super::super::Target,
) -> Result<OrderKey, Error> {
    let rank = if matches!(decl.order, Order::Ranked { .. }) && decl.fixed.is_none() {
        rank_of(schema, rows, target.1)?
    } else {
        0
    };
    Ok((decl.group, rank, decl.level, target.depth()))
}

impl DerivedState {
    /// Every unsettled producer a dispatch settles, with its target and
    /// declaration. A preview, `sees` given, settles each ranked, fixed or
    /// index producer only where it shows that producer's root, and every
    /// other one.
    pub(crate) fn settling<'s>(
        &self,
        schema: &'s Schema,
        rows: &RowSpace,
        sees: Option<&Visible<'_>>,
    ) -> impl Iterator<Item = Result<(NodeId, EntityId, &'s DerivedDecl), Error>> {
        let preview = sees.filter(|_| schema.has_footprints() || schema.has_rank_parents());
        let visible = move |node| {
            let super::super::Target(number, id, _) = self
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer target"))?;
            let decl = schema.numbered(number)?;
            if let Some(sees) = preview
                && (!matches!(decl.order, Order::Unranked) || decl.fixed.is_some())
                && !sees(self.preview_root(schema, rows, node, id)?)?
            {
                return Ok(None);
            }
            Ok(Some((node, id, decl)))
        };
        self.unsettled()
            .into_iter()
            .filter_map(move |node| visible(node).transpose())
    }
}
