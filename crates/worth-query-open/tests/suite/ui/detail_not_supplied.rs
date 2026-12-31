use worth_query_decl::{lowering::OpenOf, WorthProgram};
use worth_query_decl::lowering::{Declares, PairProducer, Settled, WorthPairProducer, WorthSettledRow};
use worth_query_open::{HomeBuilder, Unproduced};

/// The row has a restricted payload that nothing here computes.
fn installs<P, W>(builder: HomeBuilder<P>) -> HomeBuilder<P>
where
    P: WorthProgram + Declares<PairProducer, W> + Declares<Settled, W::Row>,
    W: WorthPairProducer<Row: WorthSettledRow<Detail = i64>>,
{
    builder.bind_pair_producer::<W>(
        |_, _, _| Ok::<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>(None),
        (),
    )
}

fn main() {}
