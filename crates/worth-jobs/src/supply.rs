//! The one write a job makes: the value of the answer it was asked for,
//! with the parts that value came in. The platform runs it, so an
//! application declares no action for it and a worker can name no other row.
use std::marker::PhantomData;

use worth_query_decl::lowering::{FamilyAnswer, Latest, WorthAction, WorthRow, Writes};
use worth_query_decl::{lowering::ActionDecl, lowering::ActionWrite, lowering::Reads};

use crate::WorthJob;

/// The admission of one job's value.
pub(crate) struct SupplyAnswer<J>(PhantomData<fn() -> J>);

/// The admission of one job's value and of every part it came in.
pub(crate) struct SupplyFamily<J>(PhantomData<fn() -> J>);

impl<J: WorthJob> WorthAction for SupplyAnswer<J> {
    type Basis = Latest;
    type Subject = worth_query_decl::EntityId;
    const ACTION: ActionDecl = ActionDecl::new("worth.jobs.supply_answer", 1)
        .writes(&[ActionWrite::Row(<J::Answer as WorthRow>::ROW_NAME)]);
    fn subject(&self, actor: worth_query_decl::EntityId) -> Self::Subject {
        actor
    }
}
impl<J: WorthJob> Reads<J::Answer> for SupplyAnswer<J> {}
impl<J: WorthJob> Writes<J::Answer> for SupplyAnswer<J> {}

impl<J: WorthJob<Answer: FamilyAnswer>> WorthAction for SupplyFamily<J> {
    type Basis = Latest;
    type Subject = worth_query_decl::EntityId;
    const ACTION: ActionDecl = ActionDecl::new("worth.jobs.supply_family", 1).writes(&[
        ActionWrite::Row(<J::Answer as WorthRow>::ROW_NAME),
        ActionWrite::Row(<<J::Answer as FamilyAnswer>::Part as WorthRow>::ROW_NAME),
    ]);
    fn subject(&self, actor: worth_query_decl::EntityId) -> Self::Subject {
        actor
    }
}
impl<J: WorthJob<Answer: FamilyAnswer>> Reads<J::Answer> for SupplyFamily<J> {}
impl<J: WorthJob<Answer: FamilyAnswer>> Writes<J::Answer> for SupplyFamily<J> {}
