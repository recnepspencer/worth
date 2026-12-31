//! A fold input is one required stored value, whoever builds the declaration.
use std::collections::BTreeSet;
use std::panic::catch_unwind;
use worth_query_decl::lowering::FoldLaw;
use worth_query_decl::{lowering::FoldDecl, ExactSum, WorthEntity, WorthFold};

#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item {
    pub grams: i64,
    #[worth(sensitive)]
    pub packed: Option<i64>,
    #[worth(merge = "additive_set")]
    pub codes: BTreeSet<i64>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.kit_line", from = Item, to = Item, acyclic, identifiable)]
pub struct Line {
    pub quantity: u64,
    pub scrap: Option<i64>,
    #[worth(merge = "additive_set")]
    pub steps: BTreeSet<i64>,
}

#[derive(WorthFold)]
#[worth(name = "stock.kit_mass", along = Line, node(Item::GRAMS), edge(Line::QUANTITY), summary = ExactSum<u8>)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(item: MassNode) -> ExactSum<u8> {
        ExactSum::of(item.grams)
    }
}

/// The refusal of a declaration built past the derive, if it was refused.
fn refusal(node: &'static [usize], edge: &'static [usize]) -> Option<&'static str> {
    catch_unwind(|| FoldDecl::new::<Mass>("stock.kit_mass", 1, node, edge))
        .err()
        .map(|panic| *panic.downcast::<&'static str>().unwrap())
}

#[test]
fn declaration_refuses_optional_and_additive_set_inputs_on_either_row() {
    assert_eq!(refusal(&[0], &[0]), None);
    let optional = Some("a fold input must be non-optional");
    let set = Some("a fold input must not be an additive set");
    assert_eq!(refusal(&[0, 1], &[0]), optional);
    assert_eq!(refusal(&[0], &[0, 1]), optional);
    assert_eq!(refusal(&[0, 2], &[0]), set);
    assert_eq!(refusal(&[0], &[0, 2]), set);
}
