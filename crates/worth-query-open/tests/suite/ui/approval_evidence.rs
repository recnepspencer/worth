use worth_query_decl::{EntityRef};
use worth_query_decl::lowering::{WorthAnswer, AnswerRef};
use worth_query_host::{Plan, CaseOutput};

fn replace_digest<A: worth_query_decl::lowering::WorthAction>(plan: &mut Plan<A>, other: Plan<A>) {
    plan.intent = other.intent;
}

fn replace_answer<A: WorthAnswer>(reference: &mut AnswerRef<A>, row: EntityRef<A>) {
    reference.0 = row;
}

fn omit_reference<C>(output: &mut CaseOutput<'_, C>, row: C) {
    output.row = row;
}

fn main() {}
