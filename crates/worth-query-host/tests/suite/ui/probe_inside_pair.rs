use worth_query_decl::{EntityRef, IndexProbe, WorthPairProducer, WorthRelation};
use worth_query_host::{DetailReads, PairReads};

/// A partner count would tell of rows the pair's reader may not see.
fn looks_around<W: WorthPairProducer, R: WorthRelation>(
    reads: &mut PairReads<'_, W>,
    probe: &IndexProbe,
    from: EntityRef<R::From>,
) {
    let _ = reads.probe::<W::RightIndex>(probe);
    let _ = reads.class_rows::<W::RightIndex, _>(from, probe);
    let _ = reads.neighbors::<R>(from);
}

fn looks_around_for_a_payload<W: WorthPairProducer>(reads: &mut DetailReads<'_, W>, probe: &IndexProbe) {
    let _ = reads.probe::<W::RightIndex>(probe);
}

fn main() {}
