//! Unified pair-producer detail binding: `()` for `NoDetail`, or a boxed
//! closure for a `Detailed<T, R>` payload.

use worth_query_decl::{
    lowering::DetailOf, lowering::DetailRefusalOf, lowering::EndRef, lowering::OpenOf, Detailed,
    NoDetail, ProducerRefusal, WorthPairProducer, WorthSettledRow,
};
use worth_query_settle::{ProducerReads, SettlementBindings, Unproduced};
use worth_value::WorthBinaryValue;

type DetailOutcome<W> = Result<
    DetailOf<<W as WorthPairProducer>::Row>,
    Unproduced<DetailRefusalOf<<W as WorthPairProducer>::Row>>,
>;

/// Selects the detail handler argument of [`HomeBuilder::bind_pair_producer`](crate::HomeBuilder::bind_pair_producer).
// v2-guard: law-trait
pub trait PairDetail<W: WorthPairProducer> {
    type Handler: Send + Sync + 'static;

    fn install(
        settlement: &mut SettlementBindings,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
        detail: Self::Handler,
    );
}

impl<W> PairDetail<W> for NoDetail
where
    W: WorthPairProducer<Row: WorthSettledRow<Detail = NoDetail>>,
{
    type Handler = ();

    fn install(
        settlement: &mut SettlementBindings,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
        (): (),
    ) {
        settlement.pairs_without_detail::<W>(decide);
    }
}

impl<T, R, W> PairDetail<W> for Detailed<T, R>
where
    T: WorthBinaryValue + 'static,
    R: ProducerRefusal,
    W: WorthPairProducer<Row: WorthSettledRow<Detail = Detailed<T, R>>>,
{
    type Handler = Box<
        dyn Fn(
                &mut ProducerReads<'_, W::Detail>,
                EndRef<W::Left>,
                EndRef<W::Right>,
                &OpenOf<W::Row>,
            ) -> DetailOutcome<W>
            + Send
            + Sync,
    >;

    fn install(
        settlement: &mut SettlementBindings,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
        detail: Self::Handler,
    ) {
        settlement.pairs::<W>(decide, move |reads, left, right, open| {
            detail(reads, left, right, open)
        });
    }
}
