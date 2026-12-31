use worth_query_decl::{WorthProgram};
use worth_query_decl::lowering::{Declares, Producer, WorthRecipe};
use worth_query_host::{Home, MergeReview};

fn publish<P, W>(home: &Home<P>, r: &MergeReview<P>, asked: &W::Question)
where
    P: WorthProgram + Declares<Producer, W>,
    W: WorthRecipe,
{
    let _ = r.with_candidate(|preview| {
        preview.write();
        preview.commit();
        preview.lease();
        preview.with_job(|job| Ok(home.memo_writer().persist_answer::<W>(job, asked)))
    });
}

fn main() {}
