//! Keep the issuing owner's error intact until the host classifies it.
#[derive(Debug)]
pub enum Error {
    Declaration(Box<worth_query_decl::Error>),
    Relational(Box<worth_relational::Error>),
    DerivedWrite {
        row: &'static str,
        field: &'static str,
    },
    Unsupported {
        item: &'static str,
        why: &'static str,
    },
    Undeclared {
        name: &'static str,
    },
    UnlawfulSummary {
        reduction: &'static str,
        law: &'static str,
    },
    Schema {
        producer: &'static str,
        root: &'static str,
    },
    EmissionOwner {
        producer: &'static str,
        table: &'static str,
        root: &'static str,
        required: &'static str,
    },
    ReleaseUnavailable,
    UnconfinedRead,
    RecipeBinding {
        recipe: &'static str,
    },
    ProducerUnregistered {
        producer: &'static str,
    },
    Formula {
        entity: &'static str,
        field: &'static str,
        span: Option<(u32, u32)>,
        reason: Box<str>,
    },
}

impl Error {
    pub(crate) fn unsupported(item: &'static str, why: &'static str) -> Self {
        Self::Unsupported { item, why }
    }
}

impl From<worth_query_decl::Error> for Error {
    fn from(error: worth_query_decl::Error) -> Self {
        Self::Declaration(Box::new(error))
    }
}

impl From<worth_relational::Error> for Error {
    fn from(error: worth_relational::Error) -> Self {
        Self::Relational(Box::new(error))
    }
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        worth_query_decl::Error::Value(error).into()
    }
}
