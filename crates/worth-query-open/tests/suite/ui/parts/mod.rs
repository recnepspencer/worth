use worth_query_decl::lowering::ProgramScope;
use worth_query_decl::{
    worth_part, worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthEntity,
};
use worth_query_host::{Draft, Error, InstalledAction};

#[derive(WorthEntity)]
#[worth(name = "model.body")]
pub struct Body {
    pub length: i64,
}

#[derive(WorthAction)]
#[worth(name = "model.edit", writes(Body))]
pub struct Edit {}
#[derive(WorthAction)]
#[worth(name = "model.apply", writes(Body), basis = reviewed)]
pub struct Apply {}

impl<P: ProgramScope> InstalledAction<P> for Edit {
    type Output = ();
    type Refusal = Error;

    fn apply(
        _draft: &mut Draft<'_, P, Self>,
        _input: Self,
        _resources: &P::Resources,
    ) -> Result<(), Error> {
        Ok(())
    }
}

impl<P: ProgramScope> InstalledAction<P> for Apply {
    type Output = ();
    type Refusal = Error;

    fn apply(
        _draft: &mut Draft<'_, P, Self>,
        _input: Self,
        _resources: &P::Resources,
    ) -> Result<(), Error> {
        Ok(())
    }
}

worth_part! { pub struct Model;
    declare: [Body, Edit, Apply],
}
worth_part! { pub struct Assembly; uses: [Model] }

worth_program! {
    pub struct App;
    name: "example.app",
    parts: [Model, Assembly],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
