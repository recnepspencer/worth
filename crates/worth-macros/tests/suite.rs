//! The declaration grammar: malformed `#[worth(..)]` attributes and
//! `worth_program!` input are refused at the offending token with the fix,
//! before any expansion reaches `worth-query-decl`. Expansions themselves
//! are compiled by `worth-query-decl`'s suite.
mod suite {
    mod grammar_diagnostics;
}
