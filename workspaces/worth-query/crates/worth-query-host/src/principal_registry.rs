//! `worth_query_principal_registry!`: one declaration owns how runtime users
//! map to principals: the account record whose identity is `unique` by
//! construction, the principal binding and its context, and ability-gated
//! onboarding and status actions over an open Home's global records.

mod actions_macro;
mod records_macro;

pub use worth_query_execution::facade::application_installation::{
    PrincipalRegistryKindTransfer, PrincipalRegistryMigration, PrincipalRegistryMigrationDenial,
    WorthQueryPrincipalRegistryRefusal,
};

/// Declares a schema's runtime principal registry in module `module`.
///
/// ```text
/// worth_query_principal_registry! {
///     pub mod accounts for Schema {
///         context: Desktop {
///             idempotency: u64 = worth_query_identity!(NS, idempotency),
///             denial: BodyDenial,
///         },
///         principal: Operator => OperatorRow::COL.operator_id,
///         directory: Site => SiteRow::COL.site_id,
///         onboarding: ManageOperators,
///     }
/// }
/// ```
///
/// `principal` names the application's principal entity and its identity
/// column (equality-queryable, read-only). `directory` names the entity whose
/// key column scopes every onboarding: who may onboard into it is the
/// `onboarding` ability, which must be scoped to that entity and have an
/// installed policy. Each column is a record's nominal `Row::COL.field`
/// selector. Declare both the principal and the directory in global fragments
/// and declare the onboarding policy over global records.
/// The module contains:
///
/// - `PrincipalAccount` with `PrincipalAccountFacts { external_identity,
///   status }`, `PrincipalAccountTarget` (account → principal) and
///   `PrincipalDirectory` (principal → the directory it joined). The
///   identity field is declared `unique`, so two accounts can never map one
///   identity: a racing duplicate is refused at commit, not discovered later
///   as an ambiguous principal.
/// - `Registry`, the installed principal binding, and the `context` named
///   above, which implements `ApplicationBindingContext` for every action,
///   query and eligibility question of the schema.
/// - `OnboardPrincipal` commits the principal, its enabled account and its
///   directory enrollment together.
/// - `SetPrincipalStatus` enables or disables an account.
/// - `RegistryMembers` supplies the global records, binding and operations.
///   Add it to the schema's `global_fragments`.
///
/// Each account belongs to one directory: status changes name it and refuse
/// `IdentityNotOnboarded` for an account of any other directory, exactly as
/// for an unknown identity, so one directory's operators learn nothing about
/// another's accounts. External identities stay globally unique, so
/// onboarding one already mapped anywhere refuses `IdentityAlreadyOnboarded`.
/// Build an action with `command.action(&session.global())` and submit it
/// with `session.global().run(action)`. Registry refusals carry
/// [`WorthQueryPrincipalRegistryRefusal`].
/// Seed accounts using `seed_principal` in the Home's global initial state.
/// The principal's other fields must be optional or supplied by a later action.
#[macro_export]
macro_rules! worth_query_principal_registry {
    // Each column lowers to its selection type, its selector value, and (for
    // the directory) what the actions' `scope` key names.
    (@directory $head:tt $principal:tt
        $Directory:ident => $DirectoryRow:ident :: COL . $directory_column:ident,
        onboarding: $Onboarding:ident $(,)?
    ) => {
        $crate::worth_query_principal_registry!(@lower $head $principal [
            $Directory
            [$crate::worth_query_principal_registry!(@column $DirectoryRow, $directory_column)]
            [$DirectoryRow::COL.$directory_column]
            [$DirectoryRow::COL.$directory_column]
        ] $Onboarding);
    };
    (@column $Row:ident, $column:ident) => {
        <$Row as $crate::facade::declaration::application_schema::fragment::RecordColumnMember<
            { $crate::facade::declaration::application_schema::fragment::column_member(
                ::core::stringify!($column)
            ) },
        >>::Selector
    };
    (@lower [$vis:vis $module:ident $Schema:ident $Context:ident {
            idempotency: $Key:ty = $key_identity:expr,
            denial: $Denial:ty $(,)?
        }]
        [$Principal:ident [$($PrincipalKey:tt)+] [$($principal_id:tt)+]]
        [$Directory:ident [$($DirectoryKey:tt)+] [$($directory_id:tt)+] [$($directory_scope:tt)+]]
        $Onboarding:ident
    ) => {
        $vis mod $module {
            #![allow(unused_imports, dead_code)]
            use super::*;
            use $crate::facade::declaration::application_schema::{fragment::*, *};
            use $crate::facade::declaration::authentication::{
                WorthQueryExternalPrincipalIdentity, WorthQueryExternalPrincipalIdentityBinding,
                WorthQueryPrincipalMappingStatus, WorthQueryPrincipalMappingStatusBinding,
            };

            $crate::__worth_query_principal_registry_records!(
                $Schema, $Context, $Key, $key_identity, $Denial,
                $Principal, [$($PrincipalKey)+], [$($principal_id)+],
                $Directory
            );
            $crate::__worth_query_principal_registry_actions!(
                $Schema, $Context,
                $Principal, [$($PrincipalKey)+], [$($principal_id)+],
                $Directory, [$($DirectoryKey)+], [$($directory_id)+], [$($directory_scope)+], $Onboarding
            );
        }
    };
    (
        $vis:vis mod $module:ident for $Schema:ident {
            context: $Context:ident $context:tt,
            principal: $Principal:ident => $PrincipalRow:ident :: COL . $principal_column:ident,
            directory: $($directory:tt)+
        }
    ) => {
        $crate::worth_query_principal_registry!(@directory
            [$vis $module $Schema $Context $context]
            [$Principal
                [$crate::worth_query_principal_registry!(@column $PrincipalRow, $principal_column)]
                [$PrincipalRow::COL.$principal_column]]
            $($directory)+
        );
    };
}
