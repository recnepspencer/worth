use worth_query_decl::EntityRef;
use worth_query_decl::lowering::{WorthIndex, WorthPairProducer, WorthRelation};
use worth_query_open::ProducerReads;

/// A partner count would tell of rows the pair's reader may not see.
fn looks_around<W: WorthPairProducer, R: WorthRelation>(
    reads: &mut ProducerReads<'_, W>,
    probe: <W::RightIndex as WorthIndex>::Probe,
    from: EntityRef<R::From>,
) {
    let _ = reads.probe::<W::RightIndex>(from, probe);
    let _ = reads.outgoing::<R>(from);
}

fn looks_around_for_a_payload<W: WorthPairProducer>(
    reads: &mut ProducerReads<'_, W::Detail>,
    owner: EntityRef<impl worth_query_decl::lowering::WorthEntity>,
    probe: <W::RightIndex as WorthIndex>::Probe,
) {
    let _ = reads.probe::<W::RightIndex>(owner, probe);
}

fn main() {}
