//! Monotonic debt for per-operation recovery pipelines in Query production code.
use std::{collections::BTreeSet, path::Path};

use crate::config::{diagnostic, Code, Diagnostic, Files};

use super::{item_index, ExecutionSource};

const PATH: &str = "tools/boundary-check/config/query-operation-recovery-types.txt";
const LIFECYCLE: &str = "workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/operation_recovery";

fn is_operation_recovery(name: &str) -> bool {
    // WorthQueryRecovery* is the handle/registry vocabulary. Per-operation
    // types have an operation name between the prefix and the lifecycle word.
    let Some((operation, suffix)) = name
        .strip_prefix("WorthQuery")
        .and_then(|rest| rest.rsplit_once("Recovery"))
    else {
        return false;
    };
    !operation.is_empty()
        && matches!(
            suffix,
            "" | "Failure" | "Stage" | "Release" | "ReleaseFailure" | "Outcome" | "Denial"
        )
}

fn declarations(module: &str, items: &[syn::Item], seen: &mut BTreeSet<String>) {
    for item in items {
        if let Some((name, item_index::Kind::Type | item_index::Kind::Trait, true)) =
            item_index::declaration(item)
            && is_operation_recovery(&name)
        {
            seen.insert(format!("{module}::{name}"));
        }
        if let syn::Item::Use(import) = item
            && super::mechanisms::is_public(&import.vis)
        {
            super::mechanisms::exports(&import.tree, &mut Vec::new(), &mut |path, _, alias| {
                if let Some(alias) = alias
                    && path.last() != Some(&alias)
                    && is_operation_recovery(&alias)
                {
                    seen.insert(format!("{module}::{alias}"));
                }
            });
        }
        if let syn::Item::Mod(child) = item
            && let Some((_, contents)) = &child.content
        {
            declarations(&format!("{module}::{}", child.ident), contents, seen);
        }
    }
}

fn current(sources: &[ExecutionSource<'_>]) -> Result<BTreeSet<String>, String> {
    let mut seen = BTreeSet::new();
    for source in sources {
        if !source.relative.starts_with("src/")
            || !source.text.contains("WorthQuery")
            || !source.text.contains("Recovery")
            || source
                .path
                .strip_prefix(LIFECYCLE)
                .is_some_and(|tail| tail == ".rs" || tail.starts_with('/'))
        {
            continue;
        }
        let syntax =
            syn::parse_file(source.text).map_err(|error| format!("{}: {error}", source.path))?;
        declarations(
            &item_index::module(source).join("::"),
            &syntax.items,
            &mut seen,
        );
    }
    Ok(seen)
}

fn entries(text: &str) -> Result<BTreeSet<String>, String> {
    let entries: Vec<_> = text
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .collect();
    if entries.windows(2).any(|pair| pair[0] >= pair[1])
        || entries.iter().any(|entry| {
            !entry.starts_with("worth_query")
                || !entry
                    .rsplit_once("::")
                    .is_some_and(|(_, name)| is_operation_recovery(name))
        })
    {
        return Err(format!(
            "{PATH} requires sorted, unique qualified operation recovery names"
        ));
    }
    Ok(entries.into_iter().map(str::to_owned).collect())
}

fn compare(
    current: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
    previous: Option<&BTreeSet<String>>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut report = |left: &BTreeSet<String>, right: &BTreeSet<String>, explanation| {
        out.extend(
            left.difference(right)
                .map(|name| diagnostic(Code::ExecutionBoundary, name, explanation)),
        );
    };
    report(
        current,
        allowed,
        "new operation recovery type; use Recovery<Op> and its lifecycle types",
    );
    report(
        allowed,
        current,
        "resolved operation recovery type; remove its ratchet entry",
    );
    if let Some(previous) = previous {
        report(allowed, previous, "operation recovery ratchet cannot grow");
    }
    out
}

pub(super) fn check(
    sources: &[ExecutionSource<'_>],
    files: &Files,
    repository: &Path,
    previous: Option<&str>,
) -> Result<Vec<Diagnostic>, String> {
    let previous = previous
        .map(|revision| crate::inputs::read_at_revision(repository, revision, PATH))
        .transpose()?
        .flatten();
    Ok(compare(
        &current(sources)?,
        &entries(files.get(PATH).ok_or_else(|| format!("missing {PATH}"))?)?,
        previous.as_deref().map(entries).transpose()?.as_ref(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: ExecutionSource<'_> = ExecutionSource {
        package: "worth-query-execution",
        root: "workspaces/worth-query/crates/worth-query-execution",
        relative: "src/example.rs",
        path: "workspaces/worth-query/crates/worth-query-execution/src/example.rs",
        text: r#"
            pub struct WorthQueryNewRecovery;
            pub enum WorthQueryNewRecoveryStage {}
            pub(crate) struct WorthQueryPrivateRecovery;
            pub struct WorthQueryRecoveryHandle;
            pub struct WorthQueryNewRecoveryReceipt;
            pub struct Recovery<Op>(Op);
            pub use Recovery as WorthQueryAliasedRecovery;
            mod nested {
                pub type WorthQueryNewRecoveryFailure = ();
            }
        "#,
    };
    const ALIAS: &str = "worth_query_execution::example::WorthQueryAliasedRecovery";
    const RECOVERY: &str = "worth_query_execution::example::WorthQueryNewRecovery";
    const STAGE: &str = "worth_query_execution::example::WorthQueryNewRecoveryStage";
    const FAILURE: &str = "worth_query_execution::example::nested::WorthQueryNewRecoveryFailure";

    #[test]
    fn rejects_unlisted_public_recovery_pipelines() {
        let found = current(&[SOURCE]).unwrap();
        let errors = compare(&found, &BTreeSet::new(), None);
        assert_eq!(
            errors
                .iter()
                .map(|error| error.subject.as_str())
                .collect::<Vec<_>>(),
            [ALIAS, RECOVERY, STAGE, FAILURE]
        );

        let lifecycle = ExecutionSource { path: concat!("workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/operation_recovery/stage.rs"), ..SOURCE };
        assert!(current(&[lifecycle]).unwrap().is_empty());
    }

    #[test]
    fn recorded_debt_passes_and_resolved_debt_must_be_removed() {
        let found = current(&[SOURCE]).unwrap();
        let allowed = entries(&format!("{ALIAS}\n{RECOVERY}\n{STAGE}\n{FAILURE}\n")).unwrap();
        assert!(compare(&found, &allowed, Some(&allowed)).is_empty());

        let reduced = BTreeSet::from([RECOVERY.to_owned()]);
        let errors = compare(&reduced, &allowed, Some(&allowed));
        assert_eq!(
            errors
                .iter()
                .map(|error| error.subject.as_str())
                .collect::<Vec<_>>(),
            [ALIAS, STAGE, FAILURE]
        );
        assert!(compare(&reduced, &reduced, Some(&allowed)).is_empty());
        assert_eq!(compare(&found, &allowed, Some(&reduced)).len(), 3);
    }
}
