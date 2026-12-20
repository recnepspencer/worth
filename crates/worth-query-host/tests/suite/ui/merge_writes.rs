use worth_query_decl::{Declares, Producer, WorthProducer, WorthProgram};
use worth_query_host::{Home, MergeReview, Reading};

fn publish<P, W>(home: &Home<P>, r: &MergeReview<P>)
where
    P: WorthProgram + Declares<Producer, W>,
    W: WorthProducer<Output = i64>,
{
    let _ = r.with_candidate(&r.resolutions(), |preview| {
        preview.write();
        preview.commit();
        preview.lease();
        home.produce_persisted::<W>(preview, Reading::whole_tables(b""), |_| Ok(0))
    });
}

fn main() {}
