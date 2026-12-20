from worth_app_guard.cases import Case

DOORS = {"landing_doors": ["src/land.rs", "src/release.rs"]}
FILES = {
    "src/land.rs": "r.ref_transaction()?.merge(s, None, d, a);",
    "src/release.rs": "r.merge(s); b.merge_branch(s, None, d, a); b.try_land(&request); "
                      "RefTransaction::merge(ref_transaction(b), s, None, d, a);",
}

CASES = [
    Case("builder", {"src/lib.rs": "let refs = b.ref_transaction ( );"}, errors=1),
    Case("builder with arguments", {"src/lib.rs": "SessionBranches::ref_transaction(&b);"}, errors=1),
    Case("direct landing", {"src/lib.rs": "b.merge_branch(s, None, d, a);"}, errors=1),
    Case("conditional landing", {"src/lib.rs": "b.try_land /* now */ (&request);"}, errors=1),
    Case("associated merge", {"src/lib.rs": "worth_query_host::RefTransaction :: merge(r, s, c, d, a);"}, errors=1),
    Case("renamed transaction", {"src/lib.rs": "use worth_query_host::RefTransaction as Tx; Tx::merge(r, s, c, d, a);"}, errors=1),
    Case("unrelated names", {"src/lib.rs": "Tree::merge(a, b); b.retry_land(r); b.can_merge_branch(s);"}),
    Case("masked calls", {"src/lib.rs": '// ref_transaction(b)\nconst S: &str = "RefTransaction::merge("; '
                                       '#[cfg(test)] fn f(){ b.try_land(r); b.merge_branch(s); }'}),
    Case("merge", {"src/lib.rs": "refs /* here */ .\nmerge (b);"}, errors=1),
    Case("both", {"src/lib.rs": FILES["src/land.rs"]}, errors=2),
    Case("exact files", {**FILES, "other/land.rs": "refs.merge(b);"}, errors=1, manifest=DOORS),
    Case("declared", FILES, manifest=DOORS),
    Case("preview", {"src/lib.rs": "b.preview_merge(b, None); review.with_candidate(&res, f);"}),
    Case("ignored", {"src/lib.rs": 'const S: &str = ".merge("; // ref_transaction()\n#[cfg(test)] fn f(){ a.merge(x); }'}),
]
