//! No other producer or action can claim a writer's targets.

use super::*;
use worth_query_decl::{ProgramDecl, WorthEntity, WorthProgram};

#[derive(WorthProducer)]
#[worth(name = "billing.other", subject = Invoice, output = u64, emits(Line, Charge))]
pub struct Other;

#[derive(WorthAction)]
#[worth(name = "billing.change", writes(Line))]
pub struct Change {}

#[derive(WorthEntity)]
#[worth(name = "billing.owned", owned_by = Invoice, disclosed_with=Invoice, via=invoice, local_key=Ordinal)]
pub struct Owned {
    pub number: u64,

    pub invoice: worth_query_decl::EntityRef<Invoice>,
}

#[derive(WorthProducer)]
#[worth(name = "billing.owned_writer", subject = Invoice, output = u64, emits(Owned))]
pub struct OwnedWriter;

#[test]
fn overlapping_writers_action_writes_and_owned_placement_are_rejected() {
    let parts = Billing::PARTS;
    let overlap = worth_query_decl::lowering::ProgramParts {
        producers: &[Itemize::PRODUCER, Other::PRODUCER],
        ..parts
    };
    let direct = worth_query_decl::lowering::ProgramParts {
        actions: &[Change::ACTION],
        ..parts
    };
    let owned = worth_query_decl::lowering::ProgramParts {
        entities: &[Invoice::ENTITY, Line::ENTITY, Charge::ENTITY, Owned::ENTITY],
        producers: &[OwnedWriter::PRODUCER],
        ..parts
    };
    for (parts, reason) in [
        (overlap, "one producer"),
        (direct, "cannot write"),
        (owned, "placed under its parent"),
    ] {
        let error = ProgramDecl::assemble("billing.core", 1, &parts)
            .err()
            .unwrap();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

// Hand-written marker implementations must not confer ownership.
impl worth_query_decl::lowering::Reads<Line> for Edit {}
impl worth_query_decl::Writes<Line> for Edit {}
impl<const I: u16> worth_query_decl::lowering::WritesField<Line, I> for Edit {}
impl worth_query_decl::WorthOwned for Line {
    type Parent = Invoice;
}

#[test]
fn forged_action_markers_cannot_edit_even_an_unchanged_line() {
    let (_home, s, invoice) = start(&RamDisk::new());
    let id = lines(&s)[0];
    let before = s.pin().unwrap();
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        assert!(d
            .insert(Line {
                invoice,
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

#[derive(WorthEntity)]
#[worth(name = "billing.private")]
pub struct Private {
    #[worth(sensitive)]
    pub price: u64,
}

#[derive(WorthProducer)]
#[worth(name = "billing.publish", subject = Private, output = u64, emits(Line), reads(Private::PRICE))]
pub struct Publish;

#[derive(WorthEntity)]
#[worth(name = "billing.note", disclosed_with = Line)]
pub struct Note {
    pub line: EntityRef<Line>,
}

#[derive(worth_query_decl::WorthRecord)]
#[worth(name = "billing.state", aspect_of = Line)]
pub struct State {
    pub value: u64,
}

#[derive(WorthAction)]
#[worth(name = "billing.annotate", writes(State))]
pub struct Annotate {}

worth_program! {
    pub struct Gated;
    name: "billing.gated",
    entities: [Private, Invoice, Line],
    producers: [Publish],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Shared;
    name: "billing.shared",
    entities: [Invoice, Line, Note],
    producers: [Itemize],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Annotated;
    name: "billing.annotated",
    entities: [Invoice, Line],
    records: [State],
    actions: [Annotate],
    producers: [Itemize],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn private_inputs_cannot_determine_row_existence() {
    let error = ProgramDecl::of::<Gated>().err().unwrap();
    assert!(error.to_string().contains("open inputs"), "{error}");
}

#[test]
fn an_emitted_row_cannot_own_a_disclosure_class() {
    let error = ProgramDecl::of::<Shared>().err().unwrap();
    assert!(
        error
            .to_string()
            .contains("an emitted row cannot own a disclosure class"),
        "{error}"
    );
}

#[test]
fn an_action_cannot_write_an_aspect_record_of_an_emitted_row() {
    let error = ProgramDecl::of::<Annotated>().err().unwrap();
    assert!(error.to_string().contains("cannot write"), "{error}");
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "billing.cascade", from = Line, to = Invoice, on_delete = cascade)]
pub struct Cascade;

#[derive(WorthEntity)]
#[worth(name = "billing.routed", disclosed_with = Invoice, via = invoice, local_key = Ordinal)]
pub struct Routed {
    pub invoice: EntityRef<Invoice>,
    #[worth(link = Route)]
    pub route: Option<EntityRef<Invoice>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "billing.route", from = Routed, to = Invoice, max_out = 1, on_delete = cascade)]
pub struct Route;

#[derive(WorthProducer)]
#[worth(name = "billing.router", subject = Invoice, output = u64, emits(Routed))]
pub struct Router;

#[test]
fn a_cascade_cannot_delete_produced_rows_or_own_their_bound_links() {
    use worth_query_decl::WorthRelation;
    let cascade = worth_query_decl::lowering::ProgramParts {
        relations: &[Cascade::RELATION],
        ..Billing::PARTS
    };
    let bound = worth_query_decl::lowering::ProgramParts {
        entities: &[Invoice::ENTITY, Routed::ENTITY],
        relations: &[Route::RELATION],
        producers: &[Router::PRODUCER],
        ..Billing::PARTS
    };
    for (parts, reason) in [
        (cascade, "cascade deletion cannot own"),
        (bound, "blocking bound relation"),
    ] {
        let error = ProgramDecl::assemble("billing.core", 1, &parts)
            .err()
            .unwrap();
        assert!(error.to_string().contains(reason), "{error}");
    }
}
