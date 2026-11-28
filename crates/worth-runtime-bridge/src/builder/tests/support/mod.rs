mod mapping_registrations;
mod runtime_fakes;
mod source_declarations;

pub(super) use mapping_registrations::{exact_aspect_registration, exact_registration};
pub(super) use runtime_fakes::{TestSink, TestSource, TestSourceAdapter, TestWritebackAuthority};
pub(super) use source_declarations::source_declaration;
