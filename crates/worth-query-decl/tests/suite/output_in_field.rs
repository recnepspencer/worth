//! Authored entity fields and action inputs cannot silently store a registered
//! producer or recipe's derived struct output unless explicitly annotated with
//! `#[worth(snapshot = "reason")]`. Answer rows, packed parts, emitted rows,
//! primitives, platform types, and enums are exempt.

use worth_query_decl::{
    worth_program, BlobField, BranchAuthorization, EntityRef, EvidenceRef, ProgramDecl,
    RebacPolicy, WorthAction, WorthBinaryValue, WorthEntity, WorthKey, WorthProducer, WorthRecipe,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "pricing.status")]
#[repr(u8)]
pub enum PricingStatus {
    Ready = 1,
    Stale = 2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "pricing.basis", structural)]
pub struct SignedBasis {
    pub net_cents: i64,
    pub limit_cents: i64,
}

#[derive(WorthEntity)]
#[worth(name = "pricing.book")]
pub struct Book {
    pub limit_cents: i64,
    pub status: PricingStatus,
}

#[derive(WorthRecipe)]
#[worth(
    name = "pricing.signoff_basis",
    question = EntityRef<Book>,
    output = SignedBasis,
    reads(Book::LIMIT_CENTS)
)]
pub struct SignoffBasisRecipe;

#[derive(WorthProducer)]
#[worth(
    name = "pricing.book_status",
    subject = Book,
    output = PricingStatus,
    reads(Book::LIMIT_CENTS)
)]
pub struct BookStatusProducer;

#[derive(WorthProducer)]
#[worth(
    name = "pricing.book_total",
    subject = Book,
    output = i64,
    reads(Book::LIMIT_CENTS)
)]
pub struct BookTotalProducer;

#[test]
fn authored_entity_field_storing_producer_output_without_snapshot_is_refused() {
    #[derive(WorthEntity)]
    #[worth(name = "pricing.cached_report")]
    pub struct CachedReport {
        pub basis: Option<SignedBasis>,
    }

    worth_program! {
        pub struct BadEntityProgram;
        name: "pricing.bad_entity",
        declare: [Book, CachedReport, SignoffBasisRecipe],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let err = ProgramDecl::of::<BadEntityProgram>().unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("basis"), "{msg}");
    assert!(msg.contains("snapshot"), "{msg}");
}

#[test]
fn action_field_storing_producer_output_without_snapshot_is_refused() {
    #[derive(WorthAction)]
    #[worth(name = "pricing.record_basis", writes(Book))]
    pub struct RecordBasis {
        pub basis: SignedBasis,
    }

    worth_program! {
        pub struct BadActionProgram;
        name: "pricing.bad_action",
        declare: [Book, SignoffBasisRecipe, RecordBasis],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let err = ProgramDecl::of::<BadActionProgram>().unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("basis"), "{msg}");
    assert!(msg.contains("snapshot"), "{msg}");
}

#[test]
fn empty_snapshot_reason_is_refused() {
    #[derive(WorthEntity)]
    #[worth(name = "pricing.blank_snapshot")]
    pub struct BlankSnapshot {
        #[worth(snapshot = "   ")]
        pub basis: SignedBasis,
    }

    worth_program! {
        pub struct BlankSnapshotProgram;
        name: "pricing.blank_snapshot",
        declare: [Book, BlankSnapshot, SignoffBasisRecipe],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let err = ProgramDecl::of::<BlankSnapshotProgram>().unwrap_err();
    assert!(err.to_string().contains("non-empty reason"), "{err}");
}

#[test]
fn explicit_snapshot_reason_exempt_rows_and_primitive_or_enum_outputs_succeed() {
    #[derive(WorthEntity)]
    #[worth(name = "pricing.archived_signoff")]
    pub struct ArchivedSignoff {
        #[worth(snapshot = "the signed basis must survive later repricing")]
        pub basis: SignedBasis,
        pub status: PricingStatus,
        pub total: i64,
    }

    #[derive(WorthAction)]
    #[worth(name = "pricing.archive", writes(ArchivedSignoff))]
    pub struct ArchiveSignoff {
        #[worth(snapshot = "the signed basis must survive later repricing")]
        pub basis: SignedBasis,
    }

    #[derive(WorthEntity)]
    #[worth(name = "pricing.signoff_answer", answers = SignoffBasisRecipe)]
    pub struct SignoffAnswer {
        pub book: EntityRef<Book>,
        #[worth(evidence)]
        pub asked: EvidenceRef<SignoffBasisRecipe>,
        #[worth(answer = job)]
        pub basis: Option<SignedBasis>,
    }

    #[derive(WorthEntity)]
    #[worth(name = "pricing.signoff_part", part_of = SignoffAnswer, key(seq))]
    pub struct SignoffPart {
        pub answer: EntityRef<SignoffAnswer>,
        pub seq: u64,
        #[worth(payload)]
        pub basis: BlobField<SignedBasis>,
    }

    impl worth_query_decl::lowering::FamilyAnswer for SignoffAnswer {
        type Part = SignoffPart;
        fn layout(
            _: &SignedBasis,
        ) -> Result<Vec<worth_query_decl::lowering::PartLayout<SignoffPart>>, worth_query_decl::Error>
        {
            Ok(vec![(1, ())])
        }
    }

    #[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
    #[worth(name = "pricing.slot_key", version = 1, life = owner)]
    pub struct SlotKey(u64);

    #[derive(WorthEntity)]
    #[worth(name = "pricing.emitted_basis", disclosed_with = Book, via = book, emitted_key = SlotKey)]
    pub struct EmittedBasis {
        pub book: EntityRef<Book>,
        pub basis: SignedBasis,
    }

    worth_program! {
        pub struct GoodProgram;
        name: "pricing.good",
        declare: [
            Book,
            ArchivedSignoff,
            SignoffAnswer,
            SignoffPart,
            EmittedBasis,
            SignoffBasisRecipe,
            BookStatusProducer,
            BookTotalProducer,
            ArchiveSignoff,
        ],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let program = ProgramDecl::of::<GoodProgram>().expect("program assembles cleanly");
    assert!(program.entity("pricing.archived_signoff").is_some());
}
