//! Canonical reason stored with a path's coverage posting. Callback text
//! always carries its own tag, including text that names a structural gap.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum UndecidedReason {
    Refused(String),
    Ancestor,
    Input,
    Cycle,
    TooDeep,
}

impl UndecidedReason {
    pub(crate) fn stored(self) -> String {
        match self {
            Self::Refused(reason) => format!("refused:{reason}"),
            Self::Ancestor => "ancestor".into(),
            Self::Input => "input".into(),
            Self::Cycle => "cycle".into(),
            Self::TooDeep => "depth".into(),
        }
    }

    pub(crate) fn decode(reason: &str) -> Option<Self> {
        Some(match reason {
            "ancestor" => Self::Ancestor,
            "input" => Self::Input,
            "cycle" => Self::Cycle,
            "depth" => Self::TooDeep,
            text => Self::Refused(text.strip_prefix("refused:")?.to_owned()),
        })
    }
}

/// Only gaps carry the posting. The status and its route key share the same
/// witnessed identity, so neither an index nor a status read bypasses disclosure.
pub(super) fn install(
    builder: worth_relational::SchemaBuilder,
    path: &worth_query_decl::PathDecl,
) -> worth_relational::SchemaBuilder {
    use super::aspect_id;
    use worth_relational::AspectDecl;
    let table = path.row.layout().table();
    let gap = aspect_id(path.name(), "gap", 0);
    builder
        .aspect(AspectDecl::field(
            gap,
            table,
            worth_authz::FieldPolicy::Open,
        ))
        .index(worth_relational::IndexDecl::Ordered {
            aspect: gap,
            field: 0,
        })
        .aspect(AspectDecl::fields(
            aspect_id(path.name(), "status", 0),
            table,
            &[worth_authz::FieldPolicy::Open; 2],
        ))
}
