//! The storage laws the host lowers a program under are facts of the
//! declaration alone, so assembly refuses a program the host could not
//! open: `P::declaration()` is the one place a lowering law is checked.

use worth_query_decl::{
    BoundedString, Counter, Error, Evaluation, FieldPolicy, OrderDecl, ProducerDecl, ProgramDecl,
    ProgramParts, QueryDecl, SecretField, SortDirection, WorthEntity, WorthRecord, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "store.depot", scope = home)]
pub struct Depot {
    pub badge: SecretField<u32>,
}

#[derive(WorthSchema)]
#[worth(entity = "store.shelf", scope = home)]
pub struct Shelf {
    pub stock: Counter,
}

#[derive(WorthSchema)]
#[worth(entity = "store.dock", scope = home, unique(code))]
pub struct Dock {
    pub code: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "store.bin")]
pub struct Bin {
    pub label: BoundedString<16>,
    pub stock: Counter,
    #[worth(sensitive)]
    pub cost: i64,
    pub pin: Option<SecretField<u32>>,
}

#[derive(WorthSchema)]
#[worth(entity = "store.tally")]
pub struct Tally {
    #[worth(sensitive)]
    pub hidden: Counter,
}

#[derive(WorthRecord)]
#[worth(record = "store.seal", aspect_of = Depot)]
pub struct DepotSeal {
    pub since: u32,
}

#[derive(WorthRecord)]
#[worth(record = "store.loose", scope = branch, key(rank))]
pub struct Loose {
    pub rank: u32,
}

fn refused_as(parts: &ProgramParts, item: &str, reason: &str) {
    match ProgramDecl::assemble("store.program", 1, parts) {
        Err(Error::InvalidDeclaration {
            item: found,
            reason: why,
        }) => {
            assert_eq!(found, item);
            assert!(why.contains(reason), "`{why}` should mention `{reason}`");
        }
        other => panic!("expected a refusal of `{item}`, got {other:?}"),
    }
}

#[test]
fn rows_stored_whole_hold_no_secret_or_counter_and_declare_no_constraints() {
    const SECRET: ProgramParts = ProgramParts::new().entities(&[Depot::ENTITY]);
    refused_as(&SECRET, "store.depot", "field `badge` is a secret");
    const COUNTER: ProgramParts = ProgramParts::new().entities(&[Shelf::ENTITY]);
    refused_as(
        &COUNTER,
        "store.shelf",
        "field `stock` is a secret or a merge-additive total",
    );
    const UNIQUE: ProgramParts = ProgramParts::new().entities(&[Dock::ENTITY]);
    refused_as(&UNIQUE, "store.dock", "declares no uniqueness");
    const GATED: ProgramParts = ProgramParts::new().entities(&[Tally::ENTITY]);
    refused_as(&GATED, "store.tally", "an open Counter");
}

#[test]
fn records_attach_to_branch_entities_or_are_keyed_home_rows() {
    const DOCKED: ProgramParts = ProgramParts::new()
        .entities(&[Dock::ENTITY, Bin::ENTITY])
        .records(&[Loose::RECORD]);
    // The dock refuses first; a program of bins alone isolates the record.
    refused_as(&DOCKED, "store.dock", "declares no uniqueness");
    const LOOSE: ProgramParts = ProgramParts::new()
        .entities(&[Bin::ENTITY])
        .records(&[Loose::RECORD]);
    refused_as(&LOOSE, "store.loose", "a keyed branch record is an entity");
    const SEALED: ProgramParts = ProgramParts::new()
        .entities(&[Depot::ENTITY])
        .records(&[DepotSeal::RECORD]);
    refused_as(&SEALED, "store.depot", "field `badge` is a secret");
}

#[test]
fn a_query_never_orders_or_filters_by_a_field_kept_aside() {
    const BY_STOCK: QueryDecl = QueryDecl::new("store.by_stock", "store.bin")
        .public()
        .order(&[OrderDecl::new(Bin::STOCK, SortDirection::Descending)]);
    const ORDERED: ProgramParts = ProgramParts::new()
        .entities(&[Bin::ENTITY])
        .queries(&[BY_STOCK]);
    refused_as(
        &ORDERED,
        "store.by_stock",
        "reads a Counter or secret field",
    );
    const STOCKED: QueryDecl = QueryDecl::new("store.stocked", "store.bin")
        .public()
        .filter("stock > 0");
    const FILTERED: ProgramParts = ProgramParts::new()
        .entities(&[Bin::ENTITY])
        .queries(&[STOCKED]);
    refused_as(
        &FILTERED,
        "store.stocked",
        "reads a Counter or secret field",
    );
}

#[test]
fn a_required_producer_is_fresh_unsealed_and_discloses_like_what_it_reads() {
    const PRICED: ProducerDecl = ProducerDecl::new::<u32>("store.priced", 1, Evaluation::Fresh)
        .reads(&["store.bin"])
        .required();
    const SECRET: ProgramParts = ProgramParts::new()
        .entities(&[Bin::ENTITY])
        .producers(&[PRICED]);
    refused_as(&SECRET, "store.priced", "a secret field");
    const LABELS: ProducerDecl = ProducerDecl::new::<u32>("store.labels", 1, Evaluation::Fresh)
        .reads(&["store.label"])
        .required();
    const STALE: ProducerDecl =
        ProducerDecl::new::<u32>("store.stale", 1, Evaluation::HistoryDependent)
            .reads(&["store.label"])
            .required();
    const STALE_PARTS: ProgramParts = ProgramParts::new()
        .entities(&[Label::ENTITY])
        .producers(&[STALE]);
    refused_as(
        &STALE_PARTS,
        "store.stale",
        "a history-dependent one is not lowered",
    );
    const PARTS: ProgramParts = ProgramParts::new()
        .entities(&[Label::ENTITY])
        .producers(&[LABELS]);
    let program = ProgramDecl::assemble("store.program", 1, &PARTS).expect("assembles");
    assert_eq!(
        program.produced_policy("store.labels"),
        Some(FieldPolicy::Sensitive)
    );
}

#[derive(WorthSchema)]
#[worth(entity = "store.label")]
pub struct Label {
    pub text: BoundedString<16>,
    #[worth(sensitive)]
    pub note: BoundedString<16>,
}
