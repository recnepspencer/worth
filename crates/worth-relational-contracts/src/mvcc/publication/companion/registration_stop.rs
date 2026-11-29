#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicationCompanionRegistrationStop {
    OwnerUnavailable,
    PublicationPending,
    /// A publication holds its companion epoch; head-cell installation did not run.
    HeadCellPublicationContended,
    RebindRequired,
    Superseded,
    IdentityExhausted,
    ForeignRuntime,
    HeadUnavailable,
}

impl std::fmt::Display for PublicationCompanionRegistrationStop {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::OwnerUnavailable => "publication companion owner unavailable",
            Self::PublicationPending => "companion publication pending",
            Self::HeadCellPublicationContended => "companion head cell publication contended",
            Self::RebindRequired => "publication companion rebind required",
            Self::Superseded => "publication companion registration superseded",
            Self::IdentityExhausted => "publication companion registration identity exhausted",
            Self::ForeignRuntime => "publication companion belongs to another runtime",
            Self::HeadUnavailable => "publication companion head unavailable",
        })
    }
}

impl std::error::Error for PublicationCompanionRegistrationStop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
