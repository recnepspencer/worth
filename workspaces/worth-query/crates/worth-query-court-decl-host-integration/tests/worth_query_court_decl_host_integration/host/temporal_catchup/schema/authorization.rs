//! The local principal can fire and update the reminders it owns.
use super::*;

pub struct ReminderOperationAuthorization;
struct EditReminder;
struct ReminderEditorPolicy;

impl OperationRequiresAbility<FireReminder> for EditReminder {}
impl OperationRequiresAbility<MutateReminder> for EditReminder {}

impl Registration<DesktopReminderSchema> for ReminderOperationAuthorization {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DesktopReminderSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DesktopReminderSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let editor =
            ApplicationAbilityRef::<_, EditReminder, ReminderIntent>::from_schema_identifiers(
                "EditReminder",
                "ReminderIntent",
            );
        let policy = ApplicationPolicyRef::<_, ReminderEditorPolicy>::from_schema_identifier(
            "ReminderEditorPolicy",
        );
        let owner =
            ApplicationAuthorizationPathBuilder::from_principal(entity(ReminderModel, Principal))
                .reverse(ReminderEditor::reference())
                .allow(ReminderIntent::reference());

        Ok(builder
            .policy(policy)
            .ability(editor)
            .ability_policy(editor, policy, [owner])
            .operation_requires_ability(FireReminder::reference(), editor)
            .operation_requires_ability(MutateReminder::reference(), editor))
    }
}
