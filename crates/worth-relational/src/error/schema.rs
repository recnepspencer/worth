use super::Error;

impl From<worth_schema::Error> for Error {
    fn from(error: worth_schema::Error) -> Self {
        match error {
            worth_schema::Error::Value(value) => Self::Value(value),
            worth_schema::Error::Authz(value) => Self::Authz(value),
            worth_schema::Error::UnknownTable(value) => Self::UnknownTable(value),
            worth_schema::Error::UnknownAspect(value) => Self::UnknownAspect(value),
            worth_schema::Error::UnknownRelation(value) => Self::UnknownRelation(value),
            worth_schema::Error::Schema(value) => Self::Schema(value),
            worth_schema::Error::Naming(value) => Self::Naming(value),
        }
    }
}
