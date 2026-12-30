//! A person's own action supplies a person's answer it declares it writes,
//! and never a value only a job may bring.
#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::{Approval, Ask, Attach, Count, Desk};
use worth_query_decl::EntityRef;
use worth_query_host::Draft;

fn native(d: &mut Draft<'_, Desk, Ask>, row: EntityRef<Count>) {
    let _ = d.answer(row, 7);
}

fn undeclared(d: &mut Draft<'_, Desk, Attach>, row: EntityRef<Approval>) {
    let _ = d.answer::<Approval>(row, true);
}

fn main() {}
