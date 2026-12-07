//! Who may act, as relationship paths from an operator through an active
//! assignment: approvers approve unless they also author (a deny path),
//! approvers and authors see the approver roster, site admins manage
//! operators, site readers page the site's documents and review each of them,
//! a document's approvers oversee the site that publishes it, and an approver
//! may act on its own operator record (an ability scoped to the principal).
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};

use super::operator_registration::RegisterOperatorOp;
use super::roles::{AssignDocumentRoleOp, PublishDocumentOp, RevokeAssignmentOp};
use super::schema::*;

worth_query_ability!(pub Approve scoped_to Document, in QmsSchema);
worth_query_ability!(pub ViewApprovers scoped_to Document, in QmsSchema);
worth_query_ability!(pub ReviewDocuments scoped_to Document, in QmsSchema);
worth_query_ability!(pub OverseeSite scoped_to Site, in QmsSchema);
worth_query_ability!(pub ManageOperators scoped_to Site, in QmsSchema);
worth_query_ability!(pub ReadDocuments scoped_to Site, in QmsSchema);
worth_query_ability!(pub AuditBranches scoped_to Site, in QmsSchema);
worth_query_ability!(pub MergeBranches scoped_to Site, in QmsSchema);
worth_query_ability!(pub ApproverSelfService scoped_to Operator, in QmsSchema);
worth_query_policy!(pub ApprovalPolicy in QmsSchema);
worth_query_policy!(pub RosterPolicy in QmsSchema);
worth_query_policy!(pub ReviewPolicy in QmsSchema);
worth_query_policy!(pub OversightPolicy in QmsSchema);
worth_query_policy!(pub AdministrationPolicy in QmsSchema);
worth_query_policy!(pub ReadingPolicy in QmsSchema);
worth_query_policy!(pub AuditPolicy in QmsSchema);
worth_query_policy!(pub MergePolicy in QmsSchema);
worth_query_policy!(pub SelfServicePolicy in QmsSchema);

impl worth_query_decl::facade::application_schema::OperationRequiresAbility<ApproveDocumentOp>
    for Approve
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<AssignDocumentRoleOp>
    for ManageOperators
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<RevokeAssignmentOp>
    for ManageOperators
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<PublishDocumentOp>
    for ManageOperators
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<RegisterOperatorOp>
    for ManageOperators
{
}

/// Operator → Holds → an active `role` assignment.
fn holding(role: &str) -> ApplicationAuthorizationPathBuilder<QmsSchema, Assignment, Operator> {
    ApplicationAuthorizationPathBuilder::from_principal(Operator::reference())
        .forward(Holds::reference())
        .where_equal(
            AssignmentRow::COL.role,
            ApplicationEncodedScalarValue::try_new(role.to_owned()).expect("role encodes"),
        )
        .expect("role is equality-queryable")
        .where_equal(
            AssignmentRow::COL.active,
            ApplicationEncodedScalarValue::try_new(true).expect("active encodes"),
        )
        .expect("active is equality-queryable")
}

fn on_document(role: &str) -> ApplicationAuthorizationPathBuilder<QmsSchema, Document, Operator> {
    holding(role).forward(Covers::reference())
}

fn on_site(role: &str) -> ApplicationAuthorizationPathBuilder<QmsSchema, Site, Operator> {
    holding(role).forward(Administers::reference())
}

pub struct QmsAccess;
impl Registration<QmsSchema> for QmsAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<QmsSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<QmsSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(builder
            .ability(Approve::reference())
            .ability(ViewApprovers::reference())
            .ability(ReviewDocuments::reference())
            .ability(OverseeSite::reference())
            .ability(ManageOperators::reference())
            .ability(ReadDocuments::reference())
            .ability(AuditBranches::reference())
            .ability(MergeBranches::reference())
            .ability(ApproverSelfService::reference())
            .policy(ApprovalPolicy::reference())
            .policy(RosterPolicy::reference())
            .policy(ReviewPolicy::reference())
            .policy(OversightPolicy::reference())
            .policy(AdministrationPolicy::reference())
            .policy(ReadingPolicy::reference())
            .policy(AuditPolicy::reference())
            .policy(MergePolicy::reference())
            .policy(SelfServicePolicy::reference())
            .ability_policy(
                Approve::reference(),
                ApprovalPolicy::reference(),
                [
                    on_document("approver").allow(Document::reference()),
                    on_document("author").deny(Document::reference()),
                ],
            )
            .ability_policy(
                ViewApprovers::reference(),
                RosterPolicy::reference(),
                [
                    on_document("approver").allow(Document::reference()),
                    on_document("author").allow(Document::reference()),
                ],
            )
            .ability_policy(
                ReviewDocuments::reference(),
                ReviewPolicy::reference(),
                [on_site("reader")
                    .forward(Publishes::reference())
                    .allow(Document::reference())],
            )
            .ability_policy(
                OverseeSite::reference(),
                OversightPolicy::reference(),
                [on_document("approver")
                    .reverse(Publishes::reference())
                    .allow(Site::reference())],
            )
            .ability_policy(
                ManageOperators::reference(),
                AdministrationPolicy::reference(),
                [on_site("admin").allow(Site::reference())],
            )
            .ability_policy(
                ReadDocuments::reference(),
                ReadingPolicy::reference(),
                [on_site("reader").allow(Site::reference())],
            )
            .ability_policy(
                AuditBranches::reference(),
                AuditPolicy::reference(),
                [
                    on_site("admin").allow(Site::reference()),
                    on_site("branch-auditor").allow(Site::reference()),
                ],
            )
            .ability_policy(
                MergeBranches::reference(),
                MergePolicy::reference(),
                [
                    on_site("admin").allow(Site::reference()),
                    on_site("branch-merger").allow(Site::reference()),
                ],
            )
            .ability_policy(
                ApproverSelfService::reference(),
                SelfServicePolicy::reference(),
                [holding("approver")
                    .reverse(Holds::reference())
                    .allow(Operator::reference())],
            )
            .operation_requires_ability(ApproveDocumentOp::reference(), Approve::reference())
            .operation_requires_ability(
                AssignDocumentRoleOp::reference(),
                ManageOperators::reference(),
            )
            .operation_requires_ability(
                RevokeAssignmentOp::reference(),
                ManageOperators::reference(),
            )
            .operation_requires_ability(
                PublishDocumentOp::reference(),
                ManageOperators::reference(),
            )
            .operation_requires_ability(
                RegisterOperatorOp::reference(),
                ManageOperators::reference(),
            ))
    }
}
