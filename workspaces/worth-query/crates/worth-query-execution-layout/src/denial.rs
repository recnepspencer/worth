//! Typed refusal vocabulary for lowering application and platform schema layouts.

use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable};
use worth_foundational::facade::{AspectFrontDoorConstructionDenial, ContentFormatDenial};
use worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationDenial;
use worth_relational::facade::{content::RelationalContentDenial, schema::DerivedRelationDenial};

/// Owner evidence retained when schema layout lowering is refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQuerySchemaLayoutCause {
    Content(RelationalContentDenial),
    ContentFormat(ContentFormatDenial),
    Aspect(AspectFrontDoorConstructionDenial),
    Declaration(ApplicationSchemaDeclarationDenial),
    DerivedRelation(DerivedRelationDenial),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQuerySchemaLayoutDenialKind {
    ContentAdmissionRejected,
    InvalidSchemaMember,
    RelationalSchemaRejected,
    UnsupportedManagedSource,
    SourceProgramIdentityExhausted,
    OrderedPredecessorMembershipRequired,
    OrderedPredecessorMustBeToOne,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQuerySchemaLayoutDenial {
    kind: WorthQuerySchemaLayoutDenialKind,
    subject: String,
    cause: Option<Box<WorthQuerySchemaLayoutCause>>,
}

impl WorthQuerySchemaLayoutDenial {
    pub(crate) fn new(kind: WorthQuerySchemaLayoutDenialKind, subject: impl Into<String>) -> Self {
        Self {
            kind,
            subject: subject.into(),
            cause: None,
        }
    }

    pub(crate) fn with_content_cause(self, cause: RelationalContentDenial) -> Self {
        self.with_cause(WorthQuerySchemaLayoutCause::Content(cause))
    }

    pub(crate) fn with_cause(mut self, cause: WorthQuerySchemaLayoutCause) -> Self {
        self.cause = Some(Box::new(cause));
        self
    }

    pub fn cause(&self) -> Option<&WorthQuerySchemaLayoutCause> {
        self.cause.as_deref()
    }

    pub const fn kind(&self) -> WorthQuerySchemaLayoutDenialKind {
        self.kind
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub fn into_parts(
        self,
    ) -> (
        WorthQuerySchemaLayoutDenialKind,
        String,
        Option<worth_relational::facade::content::RelationalContentDenial>,
    ) {
        let content = self.cause.and_then(|cause| match *cause {
            WorthQuerySchemaLayoutCause::Content(cause) => Some(cause),
            WorthQuerySchemaLayoutCause::ContentFormat(_) => {
                Some(RelationalContentDenial::InvalidFormat)
            }
            WorthQuerySchemaLayoutCause::Aspect(_)
            | WorthQuerySchemaLayoutCause::Declaration(_)
            | WorthQuerySchemaLayoutCause::DerivedRelation(_) => None,
        });
        (self.kind, self.subject, content)
    }
}

impl fmt::Display for WorthQuerySchemaLayoutDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for WorthQuerySchemaLayoutDenial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self.cause()? {
            WorthQuerySchemaLayoutCause::Content(cause) => Some(cause),
            WorthQuerySchemaLayoutCause::Declaration(cause) => Some(cause),
            cause @ (WorthQuerySchemaLayoutCause::ContentFormat(_)
            | WorthQuerySchemaLayoutCause::Aspect(_)
            | WorthQuerySchemaLayoutCause::DerivedRelation(_)) => Some(cause),
        }
    }
}

impl Reportable for WorthQuerySchemaLayoutDenial {
    fn denial_class(&self) -> DenialClass {
        if let Some(cause) = self.cause() {
            return cause.denial_class();
        }
        match self.kind {
            WorthQuerySchemaLayoutDenialKind::SourceProgramIdentityExhausted => {
                DenialClass::Exhausted
            }
            _ => DenialClass::InvalidInput,
        }
    }

    fn disposition(&self) -> Disposition {
        if let Some(cause) = self.cause() {
            return cause.disposition();
        }
        match self.kind {
            WorthQuerySchemaLayoutDenialKind::SourceProgramIdentityExhausted => Disposition::Final,
            _ => Disposition::CorrectInput,
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("query.layout.schema_layout").expect("valid schema layout report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        use WorthQuerySchemaLayoutDenialKind as Kind;
        match self.kind {
            Kind::ContentAdmissionRejected => "Relational rejected the layout content contract.",
            Kind::InvalidSchemaMember => "A schema member cannot be lowered into the Query layout.",
            Kind::RelationalSchemaRejected => "Relational rejected the lowered schema layout.",
            Kind::UnsupportedManagedSource => {
                "The managed source cannot be lowered into the Query layout."
            }
            Kind::SourceProgramIdentityExhausted => {
                "No more Query source program identities are available."
            }
            Kind::OrderedPredecessorMembershipRequired => {
                "Ordered predecessor requires membership."
            }
            Kind::OrderedPredecessorMustBeToOne => {
                "Ordered predecessor requires to-one membership."
            }
        }
    }
}

impl fmt::Display for WorthQuerySchemaLayoutCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for WorthQuerySchemaLayoutCause {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Content(cause) => Some(cause),
            Self::Declaration(cause) => Some(cause),
            Self::ContentFormat(_) | Self::Aspect(_) | Self::DerivedRelation(_) => None,
        }
    }
}

impl Reportable for WorthQuerySchemaLayoutCause {
    fn denial_class(&self) -> DenialClass {
        DenialClass::InvalidInput
    }

    fn disposition(&self) -> Disposition {
        Disposition::CorrectInput
    }

    fn report_code(&self) -> ReportCode {
        let code = match self {
            Self::Content(_) => "query.layout.cause.content",
            Self::ContentFormat(_) => "query.layout.cause.content_format",
            Self::Aspect(_) => "query.layout.cause.aspect",
            Self::Declaration(_) => "query.layout.cause.declaration",
            Self::DerivedRelation(_) => "query.layout.cause.derived_relation",
        };
        ReportCode::new(code).expect("valid schema layout cause report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        match self {
            Self::Content(_) => "Relational rejected content.",
            Self::ContentFormat(ContentFormatDenial::InvalidName) => {
                "The content format name is invalid."
            }
            Self::ContentFormat(ContentFormatDenial::ZeroVersion) => {
                "A content format version must be nonzero."
            }
            Self::Aspect(_) => "The aspect shape is invalid.",
            Self::Declaration(_) => "The application schema declaration is invalid.",
            Self::DerivedRelation(_) => "Relational rejected the derived relation.",
        }
    }
}
