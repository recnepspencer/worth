use super::expand;

fn derive_with(keys: &str) -> syn::Result<proc_macro2::TokenStream> {
    let source = format!(
        "#[worth_query(schema = Schema, context = Context, namespace = TASKS,
            result = Row, root = Task, scope = TaskRow::COL.key, limits = 8{keys})]
        struct Read {{ #[worth_query(scope)] key: u64 }}"
    );
    expand(&syn::parse_str(&source).unwrap())
}

#[test]
fn authorization_must_be_explicit_and_unambiguous() {
    let omitted = derive_with("").unwrap_err().to_string();
    for option in ["ability = ..", "authorization = ..", "public = true"] {
        assert!(omitted.contains(option), "{omitted}");
    }
    assert!(derive_with(", public = false").is_err());
    assert!(derive_with(", public = true, ability = View::reference()").is_err());
    assert!(
        derive_with(", ability = View::reference(), authorization = View::reference()").is_err()
    );
}

#[test]
fn authorization_lowers_to_the_declared_choice() {
    let public = derive_with(", public = true").unwrap().to_string();
    assert!(public.contains(". public ()"), "{public}");
    for key in ["ability", "authorization"] {
        let governed = derive_with(&format!(", {key} = View::reference()"))
            .unwrap()
            .to_string();
        assert!(
            governed.contains(". requires_ability (View :: reference ())"),
            "{governed}"
        );
        assert!(!governed.contains(". public ()"), "{governed}");
    }
}
