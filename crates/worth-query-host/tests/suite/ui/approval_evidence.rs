use worth_query_host::{ActionPlan, AnswerLine, AnswerRef, CaseOutput};

fn replace_digest<A>(plan: &mut ActionPlan<A>, other: ActionPlan<A>) {
    plan.proposal = other.proposal;
}

fn replace_answer(reference: &mut AnswerRef, line: AnswerLine) {
    reference.line = line;
}

fn invent_reference<C>(output: CaseOutput<'_, C>, digest: [u8; 32]) {
    let _ = output.answer(digest);
}

fn omit_reference<C>(output: &mut CaseOutput<'_, C>) {
    output.answers.clear();
}

fn main() {}
