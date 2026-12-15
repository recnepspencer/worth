//! Only content of a blob field's declared type attaches, and only to a
//! blob field. A hand-built `FieldRef` to a blob field of another content
//! type fails its declaration check, as `worth-query-decl`'s
//! `forged_field_ref` fence shows for every field type.

#[test]
fn an_attachment_of_another_content_type_or_to_a_plain_field_does_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/ui/derived_blob_attached.rs");
    cases.compile_fail("tests/suite/ui/derived_blob_foreign_content.rs");
    cases.compile_fail("tests/suite/ui/derived_blob_plain_field.rs");
}
