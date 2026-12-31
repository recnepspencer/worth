use worth_query_decl::{Error, WorthExtractor};

struct BadExtractor;

impl WorthExtractor for BadExtractor {
    const NAME: &'static str = "bad.extractor";
    type Key = Vec<u8>;
    fn extract(_bytes: &[u8]) -> Result<Vec<Self::Key>, Error> {
        Ok(Vec::new())
    }
}

fn main() {}
