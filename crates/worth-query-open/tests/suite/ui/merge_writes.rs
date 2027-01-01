use worth_query_decl::lowering::{Declares, Producer, QuestionSpec};
use worth_query_decl::WorthProgram;
use worth_query_host::{ConflictReview, Home};
use worth_query_ops::{ManagedComputeJob, OpsHome};

fn publish<P, W>(home: &Home<P>, r: &ConflictReview<P>, asked: &W::Question)
where
    P: WorthProgram + Declares<Producer, W>,
    W: QuestionSpec,
{
    let _ = r.with_candidate(|preview| {
        preview.write();
        preview.commit();
        preview.lease();
        ManagedComputeJob::on_preview(preview, |job| {
            Ok(OpsHome::new(home).memo_writer().persist_answer::<W>(job, asked))
        })
    });
}

fn main() {}
