use worth_query_decl::lowering::{FoldDisclosure, FoldLaw, FoldMode, FoldTypes, Reduced};
use worth_query_decl::ReductionLeaf;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, Error, ExactSum, ProgramDecl, RebacPolicy,
    WorthBinaryValue, WorthEntity, WorthFold, WorthReduction, WorthRelation, WorthSummary,
};

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "summary.sample", version = 1)]
pub struct Sample<const N: usize, const WIDTH: usize, const OP: u8>(Option<u8>);

impl<const N: usize, const WIDTH: usize, const OP: u8> WorthSummary for Sample<N, WIDTH, OP> {
    const MAX_WIRE_BYTES: usize = WIDTH;
    fn empty() -> Self {
        Self(None)
    }
    fn combine(&self, later: &Self) -> Self {
        match OP {
            1 => self.clone(),
            2 => later.clone(),
            3 if self.0 == Some(2) && later.0 == Some(2) => Self(None),
            _ => Self(self.0.max(later.0)),
        }
    }
    fn samples() -> Vec<Self> {
        (0..N)
            .map(|n| Self(Some(u8::try_from(n).unwrap())))
            .collect()
    }
}

impl<const N: usize, const WIDTH: usize, const OP: u8> ReductionLeaf<i64> for Sample<N, WIDTH, OP> {
    fn leaf(v: i64) -> Self {
        Self(u8::try_from(v).ok())
    }
}

#[derive(WorthEntity)]
#[worth(name = "summary.bin")]
pub struct Bin {
    pub label: i64,
}

#[derive(WorthRelation)]
#[worth(name = "summary.edge", from = Bin, to = Bin, acyclic)]
pub struct Edge;

#[derive(WorthEntity)]
#[worth(name = "summary.item", disclosed_with = Bin)]
pub struct Item {
    pub bin: EntityRef<Bin>,
    pub value: i64,
}

macro_rules! check_summary_program {
    ($mod_name:ident, $summary:ty) => {
        mod $mod_name {
            use super::*;
            #[derive(WorthReduction)]
            #[worth(name = "summary.total", on = Item, by = owner, leaf(VALUE), summary = $summary)]
            pub struct Total;
            worth_program! {
                pub struct App;
                name: "summary.app",
                declare: [Bin, Item, Total],
                authorization: BranchAuthorization::all_from(RebacPolicy::new()),
            }
            pub fn assemble() -> Result<ProgramDecl, Error> {
                ProgramDecl::of::<App>()
            }
        }
    };
}

type Valid16 = Sample<16, 1024, 0>;
type TooFewSamples = Sample<2, 16, 0>;
type TooManySamples = Sample<17, 16, 0>;
type BadLeftIdentity = Sample<3, 16, 1>;
type BadRightIdentity = Sample<3, 16, 2>;
type BadAssociativity = Sample<3, 16, 3>;

mod reduced_fold_app {
    use super::*;
    #[derive(WorthFold)]
    #[worth(
        name = "summary.fold",
        along = Edge,
        node(Bin::LABEL),
        summary = Reduced<ExactSum<u8>>,
        withheld_targets = "test fold",
        custom_law
    )]
    pub struct FoldTotal;
    impl FoldLaw for FoldTotal {
        fn node(n: FoldTotalNode) -> Reduced<ExactSum<u8>> {
            Reduced::Complete(ExactSum::of(n.label))
        }
    }
    worth_program! {
        pub struct App;
        name: "summary.fold_app",
        declare: [Bin, Edge, FoldTotal],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    pub fn assemble() -> Result<ProgramDecl, Error> {
        ProgramDecl::of::<App>()
    }
}

check_summary_program!(exact_sum_app, ExactSum<u8>);
check_summary_program!(valid_16_app, Valid16);
check_summary_program!(too_few_app, TooFewSamples);
check_summary_program!(too_many_app, TooManySamples);
check_summary_program!(left_id_app, BadLeftIdentity);
check_summary_program!(right_id_app, BadRightIdentity);
check_summary_program!(assoc_app, BadAssociativity);

fn assert_refused(res: Result<ProgramDecl, Error>, expected_law: &'static str) {
    assert!(
        matches!(res, Err(Error::UnlawfulSummary { law, .. }) if law == expected_law),
        "expected UnlawfulSummary({expected_law}), got {res:?}"
    );
}

#[test]
fn program_assembly_automatically_validates_identities_triples_and_bounds() {
    exact_sum_app::assemble().unwrap();
    reduced_fold_app::assemble().unwrap();
    valid_16_app::assemble().unwrap();
    assert_refused(too_few_app::assemble(), "sample count");
    assert_refused(too_many_app::assemble(), "sample count");
    assert_refused(left_id_app::assemble(), "left identity");
    assert_refused(right_id_app::assemble(), "right identity");
    assert_refused(assoc_app::assemble(), "associativity");
}

#[test]
fn reader_fold_passes_an_unweighted_child_through_unchanged() {
    struct Inventory;
    impl FoldTypes for Inventory {
        type Node = i64;
        type Edge = ();
        type Summary = ExactSum<u8>;
    }
    impl FoldLaw for Inventory {
        fn node(n: i64) -> Self::Summary {
            ExactSum::of(n)
        }
    }
    impl FoldDisclosure for Inventory {}
    assert_eq!(Inventory::MODE, FoldMode::Default);
    let subtotal = Inventory::node(5).combine(&Inventory::node(7));
    assert_eq!(Inventory::edge((), &subtotal).total(), Some((2, 12)));
}
