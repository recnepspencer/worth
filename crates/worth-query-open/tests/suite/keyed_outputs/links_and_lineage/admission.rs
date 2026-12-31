//! Invalid output declarations and links cannot reach publication.
use super::super::super::fixture::Supplier;
use super::*;
use worth_query_decl::lowering::{WorthAction as _, WorthEntity};
use worth_query_decl::{ProgramDecl, WorthAction, WorthEntity, WorthProgram};
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "shipping.invoice", disclosed_with=Account, via=account, local_key=PlanKey)]
pub struct InvoiceCopy {
    #[worth(weak_ref = "invoice supplier at issue")]
    pub supplier: EntityRef<Supplier>,

    pub account: worth_query_decl::EntityRef<Account>,
}

#[derive(WorthProducer)]
#[worth(name = "shipping.copy", subject = Account, output = u64, emits(InvoiceCopy))]
pub struct CopyInvoice;

#[test]
fn home_references_are_rejected_before_registering_the_writer() {
    let parts = worth_query_decl::lowering::ProgramParts {
        entities: &[Account::ENTITY, InvoiceCopy::ENTITY, Supplier::ENTITY],
        actions: &[],
        relations: &[],
        queries: &[],
        naming: &[],
        producers: &[CopyInvoice::PRODUCER],
        ..Shipping::PARTS
    };
    let err = ProgramDecl::assemble("shipping.core", 1, &parts)
        .err()
        .unwrap();
    assert!(
        err.to_string()
            .contains("emitted references require branch entities"),
        "{err}"
    );
}

#[derive(WorthAction)]
#[worth(name = "shipping.overwrite", writes(Next))]
pub struct Overwrite {}

#[test]
fn the_link_writer_is_exclusive() {
    let parts = worth_query_decl::lowering::ProgramParts {
        actions: &[Overwrite::ACTION],
        ..Shipping::PARTS
    };
    let err = ProgramDecl::assemble("shipping.core", 1, &parts)
        .err()
        .unwrap();
    assert!(err.to_string().contains("cannot write"), "{err}");
}

#[test]
fn retiring_a_name_can_leave_its_holder_and_edges_alive() {
    let w = setup(&RamDisk::new());
    let id = packages(&w.s)[0];
    let old = w.s.pin().unwrap();
    let name = old.name_of(id.id()).unwrap().unwrap();
    w.mode(7).unwrap();
    let now = w.s.pin().unwrap();
    assert!(now.edge::<Destination>(id, w.order).unwrap());
    assert!(now.name_of(id.id()).unwrap().is_none());
    assert!(matches!(
        now.resolve_name(name, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { .. }
    ));
    assert_eq!(old.name_of(id.id()).unwrap(), Some(name));
}

#[test]
fn deleting_a_subject_with_a_reverse_link_retracts_its_whole_set() {
    let w = setup(&RamDisk::new());
    let id = packages(&w.s)[0];
    let old = w.s.pin().unwrap();
    w.s.act(Run::fresh(Ship::one(ShipOp::DeleteOrder {
        order: w.order,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert!(packages(&w.s).is_empty());
    assert!(old.edge::<Destination>(id, w.order).unwrap());
}

#[test]
fn a_retired_name_disappears_when_its_disclosure_owner_leaves() {
    let w = setup(&RamDisk::new());
    let id = packages(&w.s)[0];
    let name = w.s.pin().unwrap().name_of(id.id()).unwrap().unwrap();
    w.mode(0).unwrap();
    let old = w.s.pin().unwrap();
    w.s.act(Run::fresh(Ship::one(ShipOp::DeleteAccount {
        account: w.owner,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert!(matches!(
        old.resolve_name(name, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { .. }
    ));
    assert!(w
        .s
        .pin()
        .unwrap()
        .resolve_name(name, NameSelection::Exact)
        .is_err());
}
