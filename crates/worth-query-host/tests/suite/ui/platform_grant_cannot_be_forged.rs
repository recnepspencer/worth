use worth_query_decl::lowering::{JobRun, WorthRecord};
use worth_query_host::PlatformRecordGrant;

pub fn forge<P>() -> PlatformRecordGrant<P> {
    PlatformRecordGrant {
        issuer: std::sync::Weak::new(),
        home: worth_query_host::HomeId::from_bytes([1; 16]),
        table: JobRun::RECORD.table(),
        program: std::marker::PhantomData,
    }
}

fn main() {}
