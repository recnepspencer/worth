//! Required and optional parents are distinct declarations with the same row meaning.
use super::*;
pub(super) struct OptionalModel;
impl Fragment for OptionalModel {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "input_removal";
    type Bindings = NumericModelBindings;
    type Members = (OptionalNumber,);
}
pub(super) struct RequiredModel;
impl Fragment for RequiredModel {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = <OptionalModel as Fragment>::NAME;
    type Bindings = NumericModelBindings;
    type Members = (RequiredNumber,);
}
pub(super) struct OptionalNumber;
impl Entity for OptionalNumber {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = <Number as Entity>::NAME;
    type Aspects = (Option<InputFacts>,);
    type Relations = ();
}
pub(super) struct RequiredNumber;
impl Entity for RequiredNumber {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = <Number as Entity>::NAME;
    type Aspects = (InputFacts,);
    type Relations = ();
}
