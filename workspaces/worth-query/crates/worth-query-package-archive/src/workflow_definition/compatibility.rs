//! Rebuilding typed meaning from an untrusted draft against the vocabulary a
//! workflow spec installed. Every member resolves to the ref a typed author
//! would have declared, or the draft is refused naming the node.

use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_program::{
    ApplicationWorkflowAuthoringCommand, ApplicationWorkflowAuthoringDenial,
    ApplicationWorkflowAwaitInbound, ApplicationWorkflowCommandAdapter,
    ApplicationWorkflowCondition, ApplicationWorkflowConditionOperand,
    ApplicationWorkflowEvidenceJoinPolicy, ApplicationWorkflowInboundWait,
    ApplicationWorkflowNodeIdentity, ApplicationWorkflowNodeKind, ApplicationWorkflowSpec,
    ApplicationWorkflowSubjectSelector, AuthoredWorkflowDefinition,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaDeclaration,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationWorkflowSpec;

use super::{
    DraftCondition, DraftConditionOperand, DraftConnection, DraftConnectionKind, DraftMember,
    DraftNode, WorthQueryUntrustedWorkflowDefinitionDraft,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryWorkflowDefinitionDraftDenialKind {
    /// The draft was authored under another workflow spec.
    ForeignSpec,
    /// The installed observation/audit policy differs from the authored policy.
    ChangedObservationPolicy,
    /// The installed recorded-actor policy differs from the authored policy.
    ChangedActorPolicy,
    /// A node names an operation, binding, query or capability the spec did
    /// not install.
    UnknownMember,
    /// A node names an installed member whose portable types or execution
    /// evidence contract differ from those the draft was authored against.
    ChangedMember,
    UnknownEvidenceJoinPolicy,
    InvalidSubject,
    /// An assessment applies on a relation the schema does not declare.
    UndeclaredRelation,
    SchemaUnavailable,
    /// The rebuilt nodes and connections do not author a definition.
    Authoring,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryWorkflowDefinitionDraftDenial {
    kind: WorthQueryWorkflowDefinitionDraftDenialKind,
    subject: String,
    authoring: Option<ApplicationWorkflowAuthoringDenial>,
}

impl WorthQueryWorkflowDefinitionDraftDenial {
    pub const fn kind(&self) -> WorthQueryWorkflowDefinitionDraftDenialKind {
        self.kind
    }

    /// The spec, node or connection the denial names.
    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub const fn authoring(&self) -> Option<&ApplicationWorkflowAuthoringDenial> {
        self.authoring.as_ref()
    }
}

impl std::fmt::Display for WorthQueryWorkflowDefinitionDraftDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "workflow definition draft refused: {:?} ({})",
            self.kind, self.subject
        )?;
        if let Some(authoring) = &self.authoring {
            write!(formatter, ": {authoring:?}")?;
        }
        Ok(())
    }
}

impl std::error::Error for WorthQueryWorkflowDefinitionDraftDenial {}

type Kind = WorthQueryWorkflowDefinitionDraftDenialKind;
type Denial = WorthQueryWorkflowDefinitionDraftDenial;

impl WorthQueryUntrustedWorkflowDefinitionDraft {
    /// Rebuilds the draft as a typed definition against `installed`. The
    /// result is authored, not validated: it still validates, binds and
    /// publishes through the ordinary path.
    pub fn author<Schema, Spec>(
        &self,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
    ) -> Result<AuthoredWorkflowDefinition<Spec>, Denial>
    where
        Schema: ApplicationSchema,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        if self.spec != Spec::IDENTITY.as_str() {
            return Err(denial(Kind::ForeignSpec, &self.spec));
        }
        if self.observation_policy != installed.observation_policy().persistence_identity() {
            return Err(denial(Kind::ChangedObservationPolicy, &self.spec));
        }
        if self.actor_policy != installed.actor_policy().persistence_identity() {
            return Err(denial(Kind::ChangedActorPolicy, &self.spec));
        }
        let mut schema = None;
        let mut commands = Vec::with_capacity(1 + self.nodes.len() + self.connections.len());
        for node in &self.nodes {
            let kind = resolve(node, &self.nodes, installed, &mut schema)?;
            let identity = ApplicationWorkflowNodeIdentity::new(node.identity.as_str()).map_err(
                |invalid| {
                    authoring(
                        &node.identity,
                        ApplicationWorkflowAuthoringDenial::InvalidIdentity(invalid),
                    )
                },
            )?;
            commands.push(ApplicationWorkflowAuthoringCommand::Node(identity, kind));
        }
        commands.push(
            ApplicationWorkflowAuthoringCommand::start(self.start.as_str())
                .map_err(|refused| authoring(&self.start, refused))?,
        );
        for connection in &self.connections {
            commands.push(command(connection, installed)?);
        }
        for action in &self.global_actions {
            commands.push(super::global_actions::command(action, installed)?);
        }
        ApplicationWorkflowCommandAdapter::author::<Spec>(
            self.identity.as_str(),
            self.limits,
            commands,
        )
        .map_err(|refused| authoring(&self.identity, refused))
    }
}

fn resolve<Schema, Spec>(
    node: &DraftNode,
    nodes: &[DraftNode],
    installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
    schema: &mut Option<ApplicationSchemaDeclaration<Schema>>,
) -> Result<ApplicationWorkflowNodeKind, Denial>
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    let subject = node.identity.as_str();
    let unknown = || denial(Kind::UnknownMember, subject);
    let changed = || denial(Kind::ChangedMember, subject);
    Ok(match &node.member {
        DraftMember::Operation {
            identifier,
            input_type,
            binding,
            requires_workflow_authority,
            workflow_execution_requirements,
        } => {
            let operation = installed
                .draft_operation(identifier, binding.as_deref())
                .ok_or_else(unknown)?;
            if operation.input_type().as_str() != input_type
                || operation.workflow_execution_requirements() != workflow_execution_requirements
            {
                return Err(changed());
            }
            ApplicationWorkflowNodeKind::Operation {
                operation,
                requires_workflow_authority: *requires_workflow_authority,
            }
        }
        DraftMember::Assessment {
            identifier,
            parameter_type,
            result_type,
            subject: selector,
            related_relation,
        } => {
            let assessment = installed.draft_assessment(identifier).ok_or_else(unknown)?;
            if assessment.parameter_type().as_str() != parameter_type
                || assessment.result_type().as_str() != result_type
            {
                return Err(changed());
            }
            let selector = ApplicationWorkflowSubjectSelector::from_persistence_identity(selector)
                .ok_or_else(|| denial(Kind::InvalidSubject, subject))?;
            let assessment = assessment.for_subject(selector.clone());
            ApplicationWorkflowNodeKind::Assessment(match related_relation {
                None => assessment,
                // A related relation always reads the related subject.
                Some(_) if selector != ApplicationWorkflowSubjectSelector::Related => {
                    return Err(denial(Kind::InvalidSubject, subject))
                }
                Some([relation, from, to]) => {
                    if schema.is_none() {
                        *schema = Some(
                            Schema::declaration()
                                .map_err(|_| denial(Kind::SchemaUnavailable, subject))?,
                        );
                    }
                    let declaration = schema
                        .as_ref()
                        .expect("the schema declaration was just read");
                    assessment
                        .when_related_relation_declared_in(declaration, relation, from, to)
                        .ok_or_else(|| denial(Kind::UndeclaredRelation, subject))?
                }
            })
        }
        DraftMember::Condition(condition) => ApplicationWorkflowNodeKind::Condition(
            resolve_condition(subject, condition, installed)?,
        ),
        DraftMember::Approval {
            identifier,
            capability_type,
        } => {
            let approval = installed.draft_approval(identifier).ok_or_else(unknown)?;
            if approval.capability_type().as_str() != capability_type {
                return Err(changed());
            }
            ApplicationWorkflowNodeKind::Approval(approval)
        }
        DraftMember::EvidenceJoin { policy } => ApplicationWorkflowNodeKind::EvidenceJoin(
            ApplicationWorkflowEvidenceJoinPolicy::from_identity(policy)
                .ok_or_else(|| denial(Kind::UnknownEvidenceJoinPolicy, subject))?,
        ),
        DraftMember::AwaitInbound(awaited) => {
            let origin = nodes
                .iter()
                .find(|candidate| candidate.identity == awaited.origin)
                .ok_or_else(changed)?;
            let DraftMember::Operation {
                identifier,
                binding,
                ..
            } = &origin.member
            else {
                return Err(changed());
            };
            let inbound = installed
                .draft_inbound(identifier, binding.as_deref())
                .ok_or_else(unknown)?;
            if inbound.effect() != awaited.effect
                || inbound.protocol() != &awaited.protocol
                || inbound.source_identity() != awaited.source
                || inbound.limits() != awaited.limits
            {
                return Err(changed());
            }
            let origin =
                ApplicationWorkflowNodeIdentity::new(&awaited.origin).map_err(|_| changed())?;
            ApplicationWorkflowNodeKind::AwaitInbound(ApplicationWorkflowAwaitInbound::new(
                origin,
                inbound,
                ApplicationWorkflowInboundWait::UntilInstanceDeadline,
            ))
        }
        DraftMember::Terminal => ApplicationWorkflowNodeKind::Terminal,
    })
}

/// Every operand resolves to an installed query with its authored types, then
/// the expression readmits over them.
fn resolve_condition<Schema, Spec>(
    subject: &str,
    condition: &DraftCondition,
    installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
) -> Result<ApplicationWorkflowCondition, Denial>
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    let resolve = |operand: &DraftConditionOperand| {
        let query = installed
            .draft_condition_operand(&operand.identifier)
            .ok_or_else(|| denial(Kind::UnknownMember, subject))?;
        if query.parameter_type().as_str() != operand.parameter_type
            || query.result_type().as_str() != operand.result_type
        {
            return Err(denial(Kind::ChangedMember, subject));
        }
        Ok(ApplicationWorkflowConditionOperand::new(
            operand.name.as_str(),
            query,
        ))
    };
    let admitted = match condition {
        DraftCondition::Expression { draft, operands } => ApplicationWorkflowCondition::decode(
            ARCHIVE_DECODE,
            draft,
            operands.iter().map(resolve).collect::<Result<_, _>>()?,
        ),
    };
    admitted.map_err(|refused| {
        authoring(
            subject,
            ApplicationWorkflowAuthoringDenial::Condition(refused),
        )
    })
}

fn command<Schema, Spec>(
    connection: &DraftConnection,
    installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
) -> Result<ApplicationWorkflowAuthoringCommand, Denial>
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    let (source, target) = (connection.source.as_str(), connection.target.as_str());
    let command = match connection.kind.clone() {
        DraftConnectionKind::Control(outcome) => {
            ApplicationWorkflowAuthoringCommand::control(source, outcome, target)
        }
        DraftConnectionKind::Data(flow) => {
            ApplicationWorkflowAuthoringCommand::data(source, flow, target)
        }
        DraftConnectionKind::Retry(retry) => {
            ApplicationWorkflowAuthoringCommand::retry(source, retry, target)
        }
        DraftConnectionKind::BackAction {
            operation,
            input_type,
            binding,
            requirements,
        } => {
            let rebound = installed
                .draft_operation(&operation, Some(&binding))
                .ok_or_else(|| denial(Kind::UnknownMember, source))?;
            if rebound.input_type().as_str() != input_type
                || rebound.workflow_execution_requirements() != &requirements
            {
                return Err(denial(Kind::ChangedMember, source));
            }
            ApplicationWorkflowAuthoringCommand::back_action(source, rebound, target)
        }
    };
    command.map_err(|refused| authoring(source, refused))
}

pub(super) fn denial(kind: Kind, subject: &str) -> Denial {
    Denial {
        kind,
        subject: subject.to_owned(),
        authoring: None,
    }
}

fn authoring(subject: &str, refused: ApplicationWorkflowAuthoringDenial) -> Denial {
    Denial {
        kind: Kind::Authoring,
        subject: subject.to_owned(),
        authoring: Some(refused),
    }
}
