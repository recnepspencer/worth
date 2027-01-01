//! The storage laws the host lowers a program under are facts of the
//! declaration alone, so assembly refuses a program the host could not
//! open: `ProgramDecl::of::<P>()` is the one place a lowering law is checked.

use worth_query_decl::lowering::{
    ChangedKey, FieldPolicy, RuleDecl, SortDirection, WorthAbilities, WorthEntity, WorthInvariant,
    WorthRecord,
};
use worth_query_decl::{
    advanced_naming::WorthNameRole, lowering::IndexDecl, lowering::IndexKind,
    lowering::NamingSchemeDecl, lowering::OrderDecl, lowering::ProducerDecl,
    lowering::ProgramParts, lowering::QueryDecl, lowering::RankOrder, lowering::SplitRule,
    lowering::TypeFingerprint, BoundedString, Counter, Error, ProgramDecl, Scope, ScopeRows,
    SecretField, Violation, WorthAbilities, WorthEntity, WorthRecord,
};

#[derive(WorthEntity)]
#[worth(name = "store.depot", scope = home)]
pub struct Depot {
    pub badge: SecretField<u32>,
}

#[derive(WorthEntity)]
#[worth(name = "store.shelf", scope = home)]
pub struct Shelf {
    pub stock: Counter,
}

#[derive(WorthEntity)]
#[worth(name = "store.dock", scope = home, unique(code))]
pub struct Dock {
    pub code: u32,
}

#[derive(WorthEntity)]
#[worth(name = "store.bin")]
pub struct Bin {
    pub label: BoundedString<16>,
    pub stock: Counter,
    #[worth(sensitive)]
    pub cost: i64,
    pub pin: Option<SecretField<u32>>,
}

#[derive(WorthEntity)]
#[worth(name = "store.tally")]
pub struct Tally {
    #[worth(sensitive)]
    pub hidden: Counter,
}

#[derive(WorthRecord)]
#[worth(name = "store.seal", aspect_of = Depot)]
pub struct DepotSeal {
    pub since: u32,
}

#[derive(WorthRecord)]
#[worth(name = "store.loose", scope = branch, key(rank))]
pub struct Loose {
    pub rank: u32,
}

#[derive(WorthRecord)]
#[worth(name = "store.vault", key(rank))]
pub struct Vault {
    pub rank: u32,
    pub combination: SecretField<u32>,
}

#[derive(WorthRecord)]
#[worth(name = "store.sealed_key", key(combination))]
pub struct SealedKey {
    pub combination: SecretField<u32>,
}

#[derive(WorthRecord)]
#[worth(name = "store.tally_card", key(rank))]
pub struct TallyCard {
    pub rank: u32,
    pub stock: Counter,
}

#[derive(WorthRecord)]
#[worth(name = "store.bin_seal", aspect_of = Bin)]
pub struct BinSeal {
    pub combination: SecretField<u32>,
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
fn only_a_durable_home_record_seals_a_secret_and_never_in_its_key_nor_holds_a_counter() {
    const VAULT: ProgramParts = ProgramParts::new().records(&[Vault::RECORD]);
    assert!(ProgramDecl::assemble("store.program", 1, &VAULT).is_ok());
    const SEALED_KEY: ProgramParts = ProgramParts::new().records(&[SealedKey::RECORD]);
    refused_as(
        &SEALED_KEY,
        "store.sealed_key",
        "field `combination` cannot be in a record key",
    );
    const TALLY: ProgramParts = ProgramParts::new().records(&[TallyCard::RECORD]);
    refused_as(
        &TALLY,
        "store.tally_card",
        "field `stock` is a merge-additive total",
    );
    const ASPECT: ProgramParts = ProgramParts::new()
        .entities(&[Bin::ENTITY])
        .records(&[BinSeal::RECORD]);
    refused_as(&ASPECT, "store.bin_seal", "field `combination` is a secret");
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
    const PRICED: ProducerDecl = ProducerDecl::new::<u32>("store.priced", 1)
        .subject::<Bin>()
        .reads(&[worth_query_decl::lowering::Read::Field(Bin::PIN.id())]);
    const SECRET: ProgramParts = ProgramParts::new()
        .entities(&[Bin::ENTITY])
        .producers(&[PRICED]);
    refused_as(&SECRET, "store.priced", "a secret field");
    const LABELS: ProducerDecl = ProducerDecl::new::<u32>("store.labels", 1)
        .subject::<Label>()
        .reads(&[worth_query_decl::lowering::Read::Field(Label::NOTE.id())]);
    const PARTS: ProgramParts = ProgramParts::new()
        .entities(&[Label::ENTITY])
        .producers(&[LABELS]);
    let program = ProgramDecl::assemble("store.program", 1, &PARTS).expect("assembles");
    assert_eq!(
        program.produced_policy("store.labels"),
        Some(FieldPolicy::Sensitive)
    );
}

#[derive(WorthEntity)]
#[worth(name = "store.label")]
pub struct Label {
    pub text: BoundedString<16>,
    #[worth(sensitive)]
    pub note: BoundedString<16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "store.abilities")]
pub enum StoreAbility {
    Audit,
}

#[derive(WorthEntity)]
#[worth(name = "store.ledger", unique(cost, audit))]
pub struct Ledger {
    #[worth(sensitive)]
    pub cost: BoundedString<16>,
    #[worth(capability = StoreAbility::Audit)]
    pub audit: BoundedString<16>,
}

#[test]
fn a_key_or_index_over_fields_gated_differently_is_refused() {
    const KEYED: ProgramParts = ProgramParts::new()
        .entities(&[Ledger::ENTITY])
        .abilities(&[StoreAbility::ABILITIES]);
    refused_as(
        &KEYED,
        "store.ledger",
        "a key over fields gated differently",
    );
    const WORDS: IndexDecl = IndexDecl::new(
        "store.words",
        "store.label",
        IndexKind::Bm25 {
            fields: &[0, 1],
            extractor: None,
            rank: RankOrder::Relevance,
        },
    );
    // Open and sensitive text fold to sensitive: one policy discloses it.
    const SENSITIVE: ProgramParts = ProgramParts::new()
        .entities(&[Label::ENTITY])
        .indexes(&[WORDS]);
    ProgramDecl::assemble("store.program", 1, &SENSITIVE).expect("one policy discloses it");
    const MIXED: IndexDecl = IndexDecl::new(
        "store.mixed",
        "store.ledger_text",
        IndexKind::Bm25 {
            fields: &[0, 1],
            extractor: None,
            rank: RankOrder::Relevance,
        },
    );
    const INDEXED: ProgramParts = ProgramParts::new()
        .entities(&[LedgerText::ENTITY])
        .indexes(&[MIXED])
        .abilities(&[StoreAbility::ABILITIES]);
    refused_as(
        &INDEXED,
        "store.mixed",
        "fields gated differently, never feed an index",
    );
}

#[derive(WorthEntity)]
#[worth(name = "store.ledger_text")]
pub struct LedgerText {
    #[worth(sensitive)]
    pub cost: BoundedString<16>,
    #[worth(capability = StoreAbility::Audit)]
    pub audit: BoundedString<16>,
}

#[derive(WorthEntity)]
#[worth(name = "store.yard", scope = home)]
pub struct Yard {
    pub code: u32,
}

/// Yard codes are distinct: a rule the spine checks only over branch rows.
pub struct DistinctYards;

impl ::worth_query_decl::__macro::WorthDeclaration for DistinctYards {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for DistinctYards {
    const NAME: &'static str = "store.distinct_yards";
    type Entity = Yard;

    fn prepare_scope(changed: ChangedKey<'_, Yard>) -> Scope<Yard> {
        Scope::partition(changed.scope_key())
    }

    fn check(_: &Scope<Yard>, _: ScopeRows<'_, Yard>) -> Result<(), Violation> {
        Ok(())
    }
}

#[test]
fn an_invariant_is_declared_over_a_branch_entity() {
    const PARTS: ProgramParts = ProgramParts::new()
        .entities(&[Yard::ENTITY])
        .rules(&[RuleDecl::of::<DistinctYards>()]);
    refused_as(
        &PARTS,
        "store.distinct_yards",
        "over a branch entity's rows",
    );
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "store.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "store.beside", from = Label, to = Label)]
pub struct Beside;

#[test]
fn entity_schemes_admit_typed_splits_only_on_branch_entities() {
    let plain = NamingSchemeDecl::new::<Role>("store.names", 1, "store.label");
    let naming: &'static [NamingSchemeDecl] = Box::leak(Box::new([plain]));
    let parts = ProgramParts::new()
        .entities(&[Label::ENTITY])
        .naming(naming);
    ProgramDecl::assemble("store.program", 1, &parts).expect("a plain entity scheme lowers");
    const SPLIT: &[SplitRule] = &[SplitRule::new(
        1,
        TypeFingerprint::__derived_new("store.ordinal", 1),
    )];
    let naming = Box::leak(Box::new([plain.splits(SPLIT)]));
    ProgramDecl::assemble("store.program", 1, &parts.naming(naming))
        .expect("one declared role admits multiple values");
    const HOME: &[NamingSchemeDecl] =
        &[NamingSchemeDecl::new::<Role>("store.names", 1, "store.yard").splits(SPLIT)];
    let home = ProgramParts::new().entities(&[Yard::ENTITY]).naming(HOME);
    refused_as(&home, "store.names", "branch entity");
}

mod protected_fields;
