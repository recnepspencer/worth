use worth_query_decl::{EntityRef};
use worth_query_decl::lowering::{WorthAnswer, AnswerRef};
use worth_query_host::{ActionPlan, CaseOutput};

fn replace_digest<A>(plan: &mut ActionPlan<A>, other: ActionPlan<A>) {
    plan.proposal = other.proposal;
}

fn replace_answer<A: WorthAnswer>(reference: &mut AnswerRef<A>, row: EntityRef<A>) {
    reference.0 = row;
}

fn omit_reference<C>(output: &mut CaseOutput<'_, C>, row: C) {
    output.row = row;
}

fn main() {}
