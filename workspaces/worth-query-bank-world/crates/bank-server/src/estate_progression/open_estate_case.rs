use bank_domain::schema::{DeathNotice, DeathNoticeRecord, EstateCaseRecord, EstateRecords};
use bank_domain::{
    estate::{DeathNoticeId, DeathNoticeStatus, EstateAction, EstateCaseId, EstateCaseStatus},
    schema::{
        BankSchema, DeathNoticeIdentityField, DeathNoticeStatusField, EstateCase,
        EstateCaseIdentityField, EstateCaseStatusField, EstateDeathNotice, OpenEstateCaseOperation,
    },
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryEntityResolutionDenial,
    WorthQueryInvariantDecisionPlanDenial, WorthQueryInvariantEntityIdentity,
    WorthQueryInvariantProjectionTraversalDenial,
};

use super::BankEstateProgressionDenial;

#[derive(Debug)]
pub enum BankEstateCaseOpeningProjectionDenial {
    MissingEstateIdentity,
    EstateMismatch,
    MissingCaseStatus,
    CaseNotPendingOpening,
    NoticeRelationCardinality { expected: usize, observed: usize },
    MissingNoticeIdentity,
    NoticeMismatch,
    MissingNoticeStatus,
    NoticeNotVerified,
    EntityResolution(Box<WorthQueryEntityResolutionDenial>),
    DecisionPlan(WorthQueryInvariantDecisionPlanDenial),
    Traversal(WorthQueryInvariantProjectionTraversalDenial),
}

#[derive(Clone, Copy)]
pub(crate) struct CaseOpeningCommand {
    pub(crate) estate: EstateCaseId,
    pub(crate) notice: DeathNoticeId,
}

pub(crate) fn case_opening_command(
    action: EstateAction,
) -> Result<CaseOpeningCommand, BankEstateProgressionDenial> {
    match action {
        EstateAction::OpenEstateCase { estate, notice } => {
            Ok(CaseOpeningCommand { estate, notice })
        }
        _ => Err(BankEstateProgressionDenial::CommandInput(
            "OpenEstateCaseOperation",
        )),
    }
}

pub(crate) fn project_case_opening(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        OpenEstateCaseOperation,
    >,
    estate: &WorthQueryInvariantEntityIdentity<BankSchema, EstateCase>,
    command: CaseOpeningCommand,
) -> Result<(), BankEstateCaseOpeningProjectionDenial> {
    let observed_estate = reader
        .decision_field(
            estate,
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseIdentityField",
            ),
        )?
        .ok_or(BankEstateCaseOpeningProjectionDenial::MissingEstateIdentity)?;
    if observed_estate != command.estate {
        return Err(BankEstateCaseOpeningProjectionDenial::EstateMismatch);
    }
    let status = reader
        .decision_field(
            estate,
            select_field::<_, _, _, <EstateCaseStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseStatusField",
            ),
        )?
        .ok_or(BankEstateCaseOpeningProjectionDenial::MissingCaseStatus)?;
    if status != EstateCaseStatus::PendingOpening {
        return Err(BankEstateCaseOpeningProjectionDenial::CaseNotPendingOpening);
    }
    let relations = reader.decision_relations_from(EstateDeathNotice::reference(), estate)?;
    let [relation] = relations.as_slice() else {
        return Err(
            BankEstateCaseOpeningProjectionDenial::NoticeRelationCardinality {
                expected: 1,
                observed: relations.len(),
            },
        );
    };
    let notice = relation.to();
    let observed_notice = reader
        .decision_field(
            notice,
            select_field::<_, _, _, <DeathNoticeIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                DeathNotice,
                DeathNoticeRecord,
                "DeathNoticeIdentityField",
            ),
        )?
        .ok_or(BankEstateCaseOpeningProjectionDenial::MissingNoticeIdentity)?;
    if observed_notice != command.notice {
        return Err(BankEstateCaseOpeningProjectionDenial::NoticeMismatch);
    }
    let notice_status = reader
        .decision_field(
            notice,
            select_field::<_, _, _, <DeathNoticeStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                DeathNotice,
                DeathNoticeRecord,
                "DeathNoticeStatusField",
            ),
        )?
        .ok_or(BankEstateCaseOpeningProjectionDenial::MissingNoticeStatus)?;
    if notice_status != DeathNoticeStatus::Verified {
        return Err(BankEstateCaseOpeningProjectionDenial::NoticeNotVerified);
    }
    Ok(())
}

impl From<WorthQueryEntityResolutionDenial> for BankEstateCaseOpeningProjectionDenial {
    fn from(denial: WorthQueryEntityResolutionDenial) -> Self {
        Self::EntityResolution(Box::new(denial))
    }
}

crate::bank_projection::projection_sources!(
    BankEstateCaseOpeningProjectionDenial,
    InvalidInput,
    worth_query_host::facade::Disposition::CorrectInput; EntityResolution
);

impl std::fmt::Display for BankEstateCaseOpeningProjectionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingEstateIdentity => write!(formatter, "estate case has no identity"),
            Self::EstateMismatch => {
                formatter.write_str("case-opening estate does not match command estate")
            }
            Self::MissingCaseStatus => write!(formatter, "estate case has no status"),
            Self::CaseNotPendingOpening => {
                formatter.write_str("estate case is not pending opening")
            }
            Self::NoticeRelationCardinality { expected, observed } => write!(
                formatter,
                "estate notice relation expected {expected} target, observed {observed}"
            ),
            Self::MissingNoticeIdentity => write!(formatter, "estate notice has no identity"),
            Self::NoticeMismatch => {
                formatter.write_str("estate notice does not match command notice")
            }
            Self::MissingNoticeStatus => write!(formatter, "estate notice has no status"),
            Self::NoticeNotVerified => formatter.write_str("estate notice is not verified"),
            Self::EntityResolution(denial) => denial.fmt(formatter),
            Self::DecisionPlan(denial) => denial.fmt(formatter),
            Self::Traversal(denial) => denial.fmt(formatter),
        }
    }
}
