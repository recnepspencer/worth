use worth_query_decl::{EntityRef, IndexProbe, WorthPairProducer, WorthRelation};
use worth_query_open::ProducerReads;

/// A partner count would tell of rows the pair's reader may not see.
fn looks_around<W: WorthPairProducer, R: WorthRelation>(
    reads: &mut ProducerReads<'_, W>,
    probe: &IndexProbe,
    from: EntityRef<R::From>,
) {
    let _ = reads.probe::<W::RightIndex>(from, probe);
    let _ = reads.outgoing::<R>(from);
}

fn looks_around_for_a_payload<W: WorthPairProducer>(
    reads: &mut ProducerReads<'_, W::Detail>,
    owner: EntityRef<impl worth_query_decl::WorthEntity>,
    probe: &IndexProbe,
) {
    let _ = reads.probe::<W::RightIndex>(owner, probe);
}

fn main() {}
