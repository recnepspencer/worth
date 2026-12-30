use worth_query_decl::{summary_wire_bound, validate_summary, WorthBinaryValue, WorthSummary};

#[derive(Clone, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "stock.latest", version = 1)]
struct Latest(Option<u64>);

impl WorthSummary for Latest {
    const MAX_WIRE_BYTES: usize = 1025;
    fn empty() -> Self {
        Self(None)
    }
    fn combine(&self, later: &Self) -> Self {
        Self(later.0.or(self.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(None), Self(Some(0)), Self(Some(u64::MAX))]
    }
}

fn main() {
    let _ = const { summary_wire_bound::<Latest>() };
    assert!(validate_summary::<Latest>().is_ok());
}
