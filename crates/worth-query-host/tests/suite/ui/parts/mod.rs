use worth_query_decl::{
    worth_part, worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "model.body")]
pub struct Body {
    pub length: i64,
}

#[derive(WorthAction)]
#[worth(action = "model.edit", writes(Body))]
pub struct Edit {}
#[derive(WorthAction)]
#[worth(action = "model.apply", writes(Body), basis = reviewed)]
pub struct Apply {}

worth_part! { pub struct Model; entities: [Body], actions: [Edit, Apply] }
worth_part! { pub struct Assembly; uses: [Model] }

worth_program! {
    pub struct App;
    name: "example.app",
    parts: [Model, Assembly],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
