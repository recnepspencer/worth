use worth_query_decl::{EntityRef};
use worth_query_decl::lowering::{WorthAnswer, AnswerRef};
use worth_query_host::Plan;

fn replace_digest<A: worth_query_decl::lowering::WorthAction>(plan: &mut Plan<A>, other: Plan<A>) {
    plan.intent = other.intent;
}

fn replace_answer<A: WorthAnswer>(reference: &mut AnswerRef<A>, row: EntityRef<A>) {
    reference.0 = row;
}

fn replace_review<A: worth_query_decl::lowering::WorthAction>(plan:&mut Plan<A>){
    plan.approval=None;
}

fn main() {}
