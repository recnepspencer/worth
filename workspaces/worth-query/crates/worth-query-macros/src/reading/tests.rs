use super::expand;
use syn::parse_quote;

#[test]
fn a_governed_inline_memo_requires_principal_disclosure() {
    let input = parse_quote! {
        #[worth_query(
            schema = Schema, identity = "read.item", scope = Item,
            reads(Item, authorize(ViewItem)), memoize(capacity = 2, bytes = 512)
        )]
        struct ReadItem;
    };
    let denial = expand(&input).unwrap_err();
    assert!(denial
        .to_string()
        .contains("disclosure_scope_key = principal"));
}

#[test]
fn empty_authorization_cannot_turn_into_principal_only_access() {
    let input = parse_quote! {
        #[worth_query(
            schema = Schema, identity = "read.item", scope = Item, reads(authorize())
        )]
        struct ReadItem;
    };
    let denial = expand(&input).unwrap_err();
    assert!(denial.to_string().contains("at least one ability"));
}

#[test]
fn content_access_requires_inline_authorization() {
    let input = parse_quote! {
        #[worth_query(
            schema = Schema, identity = "read.item", scope = Item,
            reads(content_fields(content_field(ItemRow::COL.payload, Payload)))
        )]
        struct ReadItem;
    };
    let denial = expand(&input).unwrap_err();
    assert!(denial.to_string().contains("requires `authorize(..)`"));
}
