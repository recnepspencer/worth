//! WAL framing belongs to the store: an embedder reaches records past one
//! frame only through admission, never by forging a frame.

#[test]
fn compile_fences_chunk_frames_stay_inside_the_store() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/forged_chunk_frame.rs");
    cases.pass("tests/suite/ui/chunked_commit.rs");
}
