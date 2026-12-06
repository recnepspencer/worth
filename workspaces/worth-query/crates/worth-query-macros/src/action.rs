//! `#[derive(WorthQueryAction)]`: one mutation action from its input struct.
//!
//! Struct keys: `schema = Schema`, `context = Context` (an
//! `ApplicationBindingContext` supplying principal, idempotency and denial),
//! `namespace = NAMESPACE`, and `decision = Decision`. For an action `Foo`,
//! `input`, `operation`, `binding` and `delivery` default to `FooInput`,
//! `FooOp`, `FooBinding` and `FooDelivery` (a source-completion delivery).
//! `result` defaults to `UnitApplicationValueBinding`. Optional keys include `outputs = Outputs`, an
//! optional `inspection_disclosure = SourceDisclosure` (the
//! `ApplicationSourceDisclosureBinding` explaining what the action wrote), the
//! flags `body` (the handler is the operation's authored body) and `program`
//! (execution requires the application program), `workflow_requirements =
//! expr` (execution requires a workflow's authority meeting those
//! `ApplicationWorkflowExecutionRequirements`, which implies the program),
//! the forwarded `access(..)`
//! block (which may `include: [path::to::fragment];` clauses shared through
//! `worth_query_access_fragment!`), inline capability lists such as
//! `reads(Task)` and an optional
//! `validate = path::to::check`, the input binding's capture-time validator
//! (`fn(&Self) -> Result<(), &'static str>`).
//!
//! Exactly one scope: a field marked `#[worth_query(scope = Selection)]`
//! (`column = ".."` for an override), `principal_scope = Selection`, or
//! `scope = Selection, scope_value = path::to::value` on the input struct, or
//! `scope = Selection, scope_const = expr` for a fixed-duty action whose scope
//! value is the same constant for every input.
//!
//! With `body`, the input binding retains its canonical input
//! (`capture_input`), which authored-body input selectors require. The derive
//! defaults its decision to the body's scoped decision and its access to a
//! read of the selected scope field when used outside an action group.
//! Every named field also receives a compile-time-typed
//! `<field>_input()` accessor (`InputMember`) for authored body builders. It expands to
//! `worth_query_structured_value_binding!`, `worth_query_operation!`, the
//! contextual `worth_query_mutation_binding!` and an `ApplicationActionDelivery`
//! impl. Each identity is the namespace's role
//! identity (`input`, `binding`, `body` or `handler`, `completion`);
//! namespace overrides keep existing wire identities. `member` (or
//! `member = ".."`) narrows a shared namespace to `root.<member>.<role>`, the
//! member defaulting to the snake_case input struct name.
use proc_macro2::TokenStream;
use syn::DeriveInput;

#[cfg(test)]
mod companion_defaults_tests;
mod emit;
mod emit_generic;
mod grammar;
mod serde_names;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod workflow_posture_tests;

pub(crate) const DERIVE: &str = "WorthQueryAction";

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let fields = crate::grammar::named_or_unit_fields(input, DERIVE)?;
    let action = grammar::ActionDeclaration::parse(input, fields)?;
    Ok(emit::action(input, &action))
}
