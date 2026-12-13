//! No other producer or action can claim a writer's targets.

use super::*;
use worth_query_decl::{ProgramDecl, WorthEntity, WorthProgram};

#[derive(WorthProducer)]
#[worth(producer = "billing.other", evaluation = fresh, output = u64, reads(Invoice), required, emits(Line, Charge))]
pub struct Other;

#[derive(WorthAction)]
#[worth(action = "billing.change", writes(Line))]
pub struct Change {}

#[derive(WorthSchema)]
#[worth(entity = "billing.owned", owned_by = Invoice)]
pub struct Owned {
    pub number: u64,
}

#[derive(WorthProducer)]
#[worth(producer = "billing.owned_writer", evaluation = fresh, output = u64, reads(Invoice), required, emits(Owned))]
pub struct OwnedWriter;

#[test]
fn overlapping_writers_action_writes_and_owned_cascades_are_rejected() {
    let parts = Billing::PARTS;
    let overlap = parts.producers(&[Itemize::PRODUCER, Other::PRODUCER]);
    let direct = parts.actions(&[Change::ACTION]);
    let cascade = parts
        .entities(&[Invoice::ENTITY, Line::ENTITY, Charge::ENTITY, Owned::ENTITY])
        .producers(&[OwnedWriter::PRODUCER]);
    for (parts, reason) in [
        (overlap, "one producer"),
        (direct, "cannot write"),
        (cascade, "cascade deletion"),
    ] {
        let error = ProgramDecl::assemble("billing.core", 1, &parts)
            .err()
            .unwrap();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[test]
fn a_writer_cannot_be_registered_with_a_scalar_callback() {
    let result = Home::<Billing>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Itemize, Invoice>(|_, _| Ok(0))
        .produce_rows::<Bill, Line>(|_, _, _| Ok(0))
        .produce::<Tax, Charge>(|_, _| Ok(0))
        .open();
    assert!(result.err().unwrap().to_string().contains("produce_rows"));
}

// Hand-written marker implementations must not confer ownership.
impl worth_query_decl::Writes<Line> for Edit {}
impl<const I: u16> worth_query_decl::WritesField<Line, I> for Edit {}
impl worth_query_decl::WorthOwned for Line {
    type Parent = Invoice;
}

#[test]
fn forged_action_markers_cannot_edit_even_an_unchanged_line() {
    let (_home, s, invoice) = start(&RamDisk::new());
    let id = lines(&s)[0];
    let before = s.pin().unwrap();
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        assert!(d
            .insert(Line {
                number: 7,
                code: 7,
                price: 7
            })
            .is_err());
        assert!(d.set(id, Line::PRICE, 10).is_err());
        assert!(d.set(id, Line::PRICE, 99).is_err());
        assert!(d.reparent(id, invoice).is_err());
        assert!(d.delete(id).is_err());
        Ok(())
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().commit(), before.commit());
}
