//! The storage laws the host lowers a program under are facts of the
//! declaration alone, so assembly refuses a program the host could not
//! open: `ProgramDecl::of::<P>()` is the one place a lowering law is checked.

use worth_query_decl::{
    BoundedString, ChangedKey, Counter, Error, FieldPolicy, IndexDecl, IndexKind, NamingSchemeDecl,
    OrderDecl, ProducerDecl, ProgramDecl, ProgramParts, QueryDecl, RankOrder, RuleDecl, Scope,
    ScopeRows, SecretField, SortDirection, SplitRule, TypeFingerprint, Violation, WorthAbilities,
    WorthEntity, WorthInvariant, WorthNameRole, WorthRecord, WorthSchema,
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

#[derive(WorthRecord)]
#[worth(record = "store.vault", key(rank))]
pub struct Vault {
    pub rank: u32,
    pub combination: SecretField<u32>,
}

#[derive(WorthRecord)]
#[worth(record = "store.sealed_key", key(combination))]
pub struct SealedKey {
    pub combination: SecretField<u32>,
}

#[derive(WorthRecord)]
#[worth(record = "store.tally_card", key(rank))]
pub struct TallyCard {
    pub rank: u32,
    pub stock: Counter,
}

#[derive(WorthRecord)]
#[worth(record = "store.bin_seal", aspect_of = Bin)]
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
    const SECRET: ProgramParts = ProgramParts {
        entities: &[Depot::ENTITY],
        ..ProgramParts::EMPTY
    };
    refused_as(&SECRET, "store.depot", "field `badge` is a secret");
    const COUNTER: ProgramParts = ProgramParts {
        entities: &[Shelf::ENTITY],
        ..ProgramParts::EMPTY
    };
    refused_as(
        &COUNTER,
        "store.shelf",
        "field `stock` is a secret or a merge-additive total",
    );
    const UNIQUE: ProgramParts = ProgramParts {
        entities: &[Dock::ENTITY],
        ..ProgramParts::EMPTY
    };
    refused_as(&UNIQUE, "store.dock", "declares no uniqueness");
    const GATED: ProgramParts = ProgramParts {
        entities: &[Tally::ENTITY],
        ..ProgramParts::EMPTY
    };
    refused_as(&GATED, "store.tally", "an open Counter");
}

#[test]
fn records_attach_to_branch_entities_or_are_keyed_home_rows() {
    const DOCKED: ProgramParts = ProgramParts {
        entities: &[Dock::ENTITY, Bin::ENTITY],
        records: &[Loose::RECORD],
        ..ProgramParts::EMPTY
    };
    // The dock refuses first; a program of bins alone isolates the record.
    refused_as(&DOCKED, "store.dock", "declares no uniqueness");
    const LOOSE: ProgramParts = ProgramParts {
        entities: &[Bin::ENTITY],
        records: &[Loose::RECORD],
        ..ProgramParts::EMPTY
    };
    refused_as(&LOOSE, "store.loose", "a keyed branch record is an entity");
    const SEALED: ProgramParts = ProgramParts {
        entities: &[Depot::ENTITY],
        records: &[DepotSeal::RECORD],
        ..ProgramParts::EMPTY
    };
    refused_as(&SEALED, "store.depot", "field `badge` is a secret");
}

#[test]
fn only_a_durable_home_record_seals_a_secret_and_never_in_its_key_nor_holds_a_counter() {
    const VAULT: ProgramParts = ProgramParts {
        records: &[Vault::RECORD],
        ..ProgramParts::EMPTY
    };
    assert!(ProgramDecl::assemble("store.program", 1, &VAULT).is_ok());
    const SEALED_KEY: ProgramParts = ProgramParts {
        records: &[SealedKey::RECORD],
        ..ProgramParts::EMPTY
    };
    refused_as(
        &SEALED_KEY,
        "store.sealed_key",
        "field `combination` cannot be in a record key",
    );
    const TALLY: ProgramParts = ProgramParts {
        records: &[TallyCard::RECORD],
        ..ProgramParts::EMPTY
    };
    refused_as(
        &TALLY,
        "store.tally_card",
        "field `stock` is a merge-additive total",
    );
    const ASPECT: ProgramParts = ProgramParts {
        entities: &[Bin::ENTITY],
        records: &[BinSeal::RECORD],
        ..ProgramParts::EMPTY
    };
    refused_as(&ASPECT, "store.bin_seal", "field `combination` is a secret");
}

#[test]
fn a_query_never_orders_or_filters_by_a_field_kept_aside() {
    const BY_STOCK: QueryDecl = QueryDecl::new("store.by_stock", "store.bin")
        .public()
        .order(&[OrderDecl::new(Bin::STOCK, SortDirection::Descending)]);
    const ORDERED: ProgramParts = ProgramParts {
        entities: &[Bin::ENTITY],
        queries: &[BY_STOCK],
        ..ProgramParts::EMPTY
    };
    refused_as(
        &ORDERED,
        "store.by_stock",
        "reads a Counter or secret field",
    );
    const STOCKED: QueryDecl = QueryDecl::new("store.stocked", "store.bin")
        .public()
        .filter("stock > 0");
    const FILTERED: ProgramParts = ProgramParts {
        entities: &[Bin::ENTITY],
        queries: &[STOCKED],
        ..ProgramParts::EMPTY
    };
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
        .reads(&[worth_query_decl::Read::Field(Bin::PIN.id())]);
    const SECRET: ProgramParts = ProgramParts {
        entities: &[Bin::ENTITY],
        producers: &[PRICED],
        ..ProgramParts::EMPTY
    };
    refused_as(&SECRET, "store.priced", "a secret field");
    const LABELS: ProducerDecl = ProducerDecl::new::<u32>("store.labels", 1)
        .subject::<Label>()
        .reads(&[worth_query_decl::Read::Field(Label::NOTE.id())]);
    const PARTS: ProgramParts = ProgramParts {
        entities: &[Label::ENTITY],
        producers: &[LABELS],
        ..ProgramParts::EMPTY
    };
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "store.abilities")]
pub enum StoreAbility {
    Audit,
}

#[derive(WorthSchema)]
#[worth(entity = "store.ledger", unique(cost, audit))]
pub struct Ledger {
    #[worth(sensitive)]
    pub cost: BoundedString<16>,
    #[worth(capability = StoreAbility::Audit)]
    pub audit: BoundedString<16>,
}

#[test]
fn a_key_or_index_over_fields_gated_differently_is_refused() {
    const KEYED: ProgramParts = ProgramParts {
        entities: &[Ledger::ENTITY],
        abilities: &[StoreAbility::ABILITIES],
        ..ProgramParts::EMPTY
    };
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
    const SENSITIVE: ProgramParts = ProgramParts {
        entities: &[Label::ENTITY],
        indexes: &[WORDS],
        ..ProgramParts::EMPTY
    };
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
    const INDEXED: ProgramParts = ProgramParts {
        entities: &[LedgerText::ENTITY],
        indexes: &[MIXED],
        abilities: &[StoreAbility::ABILITIES],
        ..ProgramParts::EMPTY
    };
    refused_as(
        &INDEXED,
        "store.mixed",
        "fields gated differently, never feed an index",
    );
}

#[derive(WorthSchema)]
#[worth(entity = "store.ledger_text")]
pub struct LedgerText {
    #[worth(sensitive)]
    pub cost: BoundedString<16>,
    #[worth(capability = StoreAbility::Audit)]
    pub audit: BoundedString<16>,
}

#[derive(WorthSchema)]
#[worth(entity = "store.yard", scope = home)]
pub struct Yard {
    pub code: u32,
}

/// Yard codes are distinct: a rule the spine checks only over branch rows.
pub struct DistinctYards;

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
    const PARTS: ProgramParts = ProgramParts {
        entities: &[Yard::ENTITY],
        rules: &[RuleDecl::of::<DistinctYards>()],
        ..ProgramParts::EMPTY
    };
    refused_as(
        &PARTS,
        "store.distinct_yards",
        "over a branch entity's rows",
    );
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "store.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(WorthSchema)]
#[worth(relation = "store.beside", from = Label, to = Label)]
pub struct Beside;

#[test]
fn entity_schemes_admit_typed_splits_only_on_branch_entities() {
    let plain = NamingSchemeDecl::new::<Role>("store.names", 1, "store.label");
    let naming: &'static [NamingSchemeDecl] = Box::leak(Box::new([plain]));
    let parts = ProgramParts {
        entities: &[Label::ENTITY],
        naming,
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("store.program", 1, &parts).expect("a plain entity scheme lowers");
    const SPLIT: &[SplitRule] = &[SplitRule::new(
        1,
        TypeFingerprint::__derived_new("store.ordinal", 1),
    )];
    let naming = Box::leak(Box::new([plain.splits(SPLIT)]));
    ProgramDecl::assemble("store.program", 1, &ProgramParts { naming, ..parts })
        .expect("one declared role admits multiple values");
    const HOME: &[NamingSchemeDecl] =
        &[NamingSchemeDecl::new::<Role>("store.names", 1, "store.yard").splits(SPLIT)];
    let home = ProgramParts {
        entities: &[Yard::ENTITY],
        naming: HOME,
        ..ProgramParts::EMPTY
    };
    refused_as(&home, "store.names", "branch entity");
}

#[test]
fn assembly_refuses_indexes_on_records_and_dependencies_without_automatic_stages() {
    const BY_RANK: IndexDecl = IndexDecl::new(
        "store.by_rank",
        "store.vault",
        IndexKind::Ordered { fields: &[0] },
    );
    const INDEXED: ProgramParts = ProgramParts {
        records: &[Vault::RECORD],
        indexes: &[BY_RANK],
        ..ProgramParts::EMPTY
    };
    refused_as(&INDEXED, "store.by_rank", "record");
    const FIRST: ProducerDecl = ProducerDecl::new::<u32>("store.first", 1)
        .subject::<Label>()
        .reads(&[worth_query_decl::Read::Field(Label::NOTE.id())]);
    #[derive(worth_query_decl::WorthProducer)]
    #[worth(producer = "store.missing", subject = Label, output = u32, reads(Label::NOTE))]
    struct Missing;
    const LATER: ProducerDecl = ProducerDecl::new::<u32>("store.later", 1)
        .subject::<Label>()
        .reads(&[worth_query_decl::Read::Uses(
            worth_query_decl::ProducerRef::of::<Missing>(),
            "store.label",
        )]);
    const STAGES: ProgramParts = ProgramParts {
        entities: &[Label::ENTITY],
        producers: &[FIRST, LATER],
        ..ProgramParts::EMPTY
    };
    refused_as(&STAGES, "store.later", "settled producer");
}

#[test]
fn a_display_label_cannot_form_part_of_a_record_address() {
    use worth_query_decl::Label;
    #[derive(WorthRecord)]
    #[worth(record = "store.badge", key(rank, title))]
    struct Badge {
        rank: u32,
        title: Label<20>,
    }
    const BADGE: ProgramParts = ProgramParts {
        records: &[Badge::RECORD],
        ..ProgramParts::EMPTY
    };
    refused_as(&BADGE, "store.badge", "display label");
}

#[test]
fn a_hand_built_label_reader_cannot_target_an_emitted_key() {
    use worth_query_decl::{EntityRef, WorthKey, WorthRelation};

    #[derive(WorthSchema)]
    #[worth(entity = "store.list")]
    pub struct List {
        pub title: worth_query_decl::Label<32>,
    }
    #[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
    #[worth(key = "store.position", version = 1, life = owner)]
    pub struct Position(u64);
    #[derive(WorthSchema)]
    #[worth(entity = "store.line", disclosed_with = List, via = list, emitted_key = Position)]
    pub struct Line {
        pub list: EntityRef<List>,
    }
    #[derive(WorthSchema)]
    #[worth(relation = "store.includes", from = List, to = Line)]
    pub struct Includes;

    const WRITE: ProducerDecl = ProducerDecl::new::<u32>("store.write", 1)
        .subject::<List>()
        .emits::<Line>();
    const LINK: ProducerDecl = ProducerDecl::new::<u32>("store.link", 1)
        .subject::<List>()
        .emits::<Includes>()
        .targets(&[Line::ENTITY]);
    const PARTS: ProgramParts = ProgramParts {
        entities: &[List::ENTITY, Line::ENTITY],
        relations: &[Includes::RELATION],
        producers: &[WRITE, LINK],
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("store.program", 1, &PARTS).unwrap();
    const BAD: ProgramParts = ProgramParts {
        producers: &[WRITE, LINK.labels(&[List::TITLE.id()])],
        ..PARTS
    };
    refused_as(&BAD, "store.link", "a labels reader cannot declare targets");
}

#[test]
fn a_settled_read_of_a_label_must_declare_it_at_assembly() {
    use worth_query_decl::{Label, Read};
    #[derive(WorthSchema)]
    #[worth(entity = "store.sign")]
    pub struct Sign {
        pub text: Label<16>,
    }
    const READ: ProducerDecl = ProducerDecl::new::<bool>("store.show", 1)
        .subject::<Sign>()
        .reads(&[Read::Field(Sign::TEXT.id())]);
    const PARTS: ProgramParts = ProgramParts {
        entities: &[Sign::ENTITY],
        producers: &[READ],
        ..ProgramParts::EMPTY
    };
    refused_as(&PARTS, "store.show", "declare labels");
    const VALID: ProgramParts = ProgramParts {
        producers: &[READ.labels(&[Sign::TEXT.id()])],
        ..PARTS
    };
    ProgramDecl::assemble("store.program", 1, &VALID).unwrap();
}
