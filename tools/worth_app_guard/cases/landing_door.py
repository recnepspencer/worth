from worth_app_guard.cases import Case

DOORS = {"landing_doors": ["src/land.rs", "src/release.rs"]}
FILES = {"src/land.rs": "r.ref_transaction()?.merge(s, None, d, a);", "src/release.rs": "r.merge(s);"}

CASES = [
    Case("builder", {"src/lib.rs": "let refs = b.ref_transaction ( );"}, errors=1),
    Case("merge", {"src/lib.rs": "refs /* here */ .\nmerge (b);"}, errors=1),
    Case("both", {"src/lib.rs": FILES["src/land.rs"]}, errors=2),
    Case("exact files", {**FILES, "other/land.rs": "refs.merge(b);"}, errors=1, manifest=DOORS),
    Case("declared", FILES, manifest=DOORS),
    Case("preview", {"src/lib.rs": "b.preview_merge(b, None); review.with_candidate(&res, f);"}),
    Case("ignored", {"src/lib.rs": 'const S: &str = ".merge("; // ref_transaction()\n#[cfg(test)] fn f(){ a.merge(x); }'}),
]
