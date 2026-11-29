//! Versioned carrier/case meaning, independent of live graph authority.
use super::{ApplicationProjectedMemberCaseRef, ApplicationProjectedMemberDomainRef};
use crate::archive_decode_authority::ArchiveDecodeAuthority;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationProjectedMemberDomainDefinitionDenial {
    UnsupportedVersion { observed: u16 },
    InvalidIdentifier,
    EmptyCases,
    DuplicateCase,
    NonCanonicalCaseOrder,
    MissingCarrier,
    DuplicateDomain,
    EntityNameCollision,
    ForeignCase,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct WorthQueryPortableProjectedMemberDomainParts {
    pub semantic_version: u16,
    pub domain: String,
    pub carrier: String,
    pub cases: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ErasedApplicationProjectedMemberDomainDefinition {
    parts: WorthQueryPortableProjectedMemberDomainParts,
}
impl ErasedApplicationProjectedMemberDomainDefinition {
    pub const CURRENT_VERSION: u16 = 1;

    /// Preserve the portable roster so validation can refuse noncanonical input.
    pub fn from_untrusted_parts(
        _: ArchiveDecodeAuthority,
        parts: WorthQueryPortableProjectedMemberDomainParts,
    ) -> Self {
        Self { parts }
    }
    pub fn parts(&self) -> &WorthQueryPortableProjectedMemberDomainParts {
        &self.parts
    }
    pub fn validate(&self) -> Result<(), ApplicationProjectedMemberDomainDefinitionDenial> {
        super::validation::validate_definition(&self.parts)
    }
}

pub struct ApplicationProjectedMemberDomainDefinition<Schema, Domain, Carrier> {
    reference: ApplicationProjectedMemberDomainRef<Schema, Domain, Carrier>,
    cases: Vec<String>,
}
impl<S, D, C> ApplicationProjectedMemberDomainDefinition<S, D, C> {
    pub fn new(reference: ApplicationProjectedMemberDomainRef<S, D, C>) -> Self {
        Self {
            reference,
            cases: Vec::new(),
        }
    }
    /// Builds a domain from the roster of its typed case enum.
    pub fn from_cases<Case: super::FiniteCase>(
        reference: ApplicationProjectedMemberDomainRef<S, D, C>,
    ) -> Self {
        Self {
            reference,
            cases: Case::CASES
                .iter()
                .map(|case| case.identifier().to_owned())
                .collect(),
        }
    }

    pub fn case<Case>(
        mut self,
        case: ApplicationProjectedMemberCaseRef<S, D, Case>,
    ) -> Result<Self, ApplicationProjectedMemberDomainDefinitionDenial> {
        if case.domain() != self.reference.name() {
            return Err(ApplicationProjectedMemberDomainDefinitionDenial::ForeignCase);
        }
        self.cases.push(case.name().to_owned());
        Ok(self)
    }
    pub(super) fn into_erased(mut self) -> ErasedApplicationProjectedMemberDomainDefinition {
        self.cases.sort();
        ErasedApplicationProjectedMemberDomainDefinition {
            parts: WorthQueryPortableProjectedMemberDomainParts {
                semantic_version: ErasedApplicationProjectedMemberDomainDefinition::CURRENT_VERSION,
                domain: self.reference.name().into(),
                carrier: self.reference.carrier().into(),
                cases: self.cases,
            },
        }
    }
}
