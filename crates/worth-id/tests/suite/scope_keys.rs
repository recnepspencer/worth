use worth_id::{Derivation, ScopeKey};

#[test]
fn scope_namespaces_are_disjoint_and_inputs_are_framed() {
    let named = ScopeKey::named("commercial");
    let derived = ScopeKey::derived("commercial", b"");
    assert_eq!(ScopeKey::DEFAULT.get(), 0);
    assert_ne!(named, ScopeKey::DEFAULT);
    assert_eq!(named.get() >> 62, 0);
    assert_eq!(derived.get() >> 62, 1);
    let mask = (1_u64 << 62) - 1;
    let hash = Derivation::application("worth.scope.named.v1")
        .framed(b"commercial")
        .word();
    assert_eq!(named.get(), hash & mask);
    let payload = Derivation::application("worth.scope.derived.v1")
        .framed(b"commercial")
        .framed(b"")
        .word();
    assert_eq!(derived.get() & mask, payload & mask);
    assert_ne!(ScopeKey::derived("ab", b"c"), ScopeKey::derived("a", b"bc"));
    for raw in [1 << 63, u64::MAX - 64, u64::MAX] {
        let platform = ScopeKey::__from_raw_storage(raw);
        assert_eq!(platform.get(), raw);
        assert!(![ScopeKey::DEFAULT, named, derived].contains(&platform));
    }
}

#[test]
#[should_panic(expected = "scope name must be nonempty")]
fn empty_name_is_refused() {
    ScopeKey::named("");
}

#[test]
#[should_panic(expected = "scope namespace must be nonempty")]
fn empty_namespace_is_refused() {
    ScopeKey::derived("", b"key");
}
