use super::{python, quote, typescript, ClientContract, Group, Operation, Post};
use std::collections::BTreeMap;

pub(super) struct Language {
    ext: &'static str,
    index: &'static str,
    runtime: &'static str,
    header: &'static str,
    page: fn(&Operation<'_>, &mut String, &mut String) -> String,
    action: fn(&Post<'_>, &mut String) -> String,
    live: &'static str,
    live_exports: &'static str,
    subscription: fn(&Operation<'_>) -> String,
    group: fn(&Group) -> String,
    media: &'static str,
    media_exports: &'static str,
}

pub(super) const TYPESCRIPT: Language = Language {
    ext: "ts",
    index: "index.ts",
    runtime: include_str!("runtime.ts"),
    header: "export * from './runtime';\n",
    page: typescript::emit,
    action: typescript::action,
    live: include_str!("live.ts"),
    live_exports: "export * from './live';\n",
    subscription: typescript::subscription,
    group: typescript::group,
    media: include_str!("media.ts"),
    media_exports: "export * from './media';\n",
};

pub(super) const PYTHON: Language = Language {
    ext: "py",
    index: "__init__.py",
    runtime: include_str!("runtime.py"),
    header: "from .runtime import ActionAdapter, ActionResult, ClientResult, Problem, RequestAdapter, Response, Result, Failure, Refused, Decode, Page, Success, Executed, Replayed, Omitted\n",
    page: python::emit,
    action: python::action,
    live: include_str!("live.py"),
    live_exports: "from .live import Subscription, LiveRoute, Reset, Delta, UpToDate, Revoked, KeepAlive, Enter, Leave, Update, Bucket, Upsert, Remove\n",
    subscription: python::subscription,
    group: python::group,
    media: include_str!("media.py"),
    media_exports: "from .media import MediaAdapter, MediaResponse, Download, MediaRoute, Upload\n",
};

impl Language {
    pub(super) fn emit(&self, contract: &ClientContract<'_>) -> BTreeMap<String, String> {
        let ext = self.ext;
        let mut files = BTreeMap::new();
        let mut exports = self.header.to_owned();
        files.insert(format!("runtime.{ext}"), self.runtime.replace("\r\n", "\n"));
        for route in &contract.routes {
            let types = files
                .entry(format!("types/{}.{ext}", route.entity))
                .or_default();
            let body = (self.page)(route, types, &mut exports);
            files.insert(format!("routes/{}.{ext}", route.slug), body);
        }
        for route in &contract.actions {
            files.insert(
                format!("routes/{}.{ext}", route.slug),
                (self.action)(route, &mut exports),
            );
        }
        if !contract.routes.is_empty() || !contract.groups.is_empty() {
            files.insert(format!("live.{ext}"), self.live.replace("\r\n", "\n"));
            exports.push_str(self.live_exports);
        }
        if !contract.media.is_empty() {
            files.insert(format!("media.{ext}"), self.media.replace("\r\n", "\n"));
            exports.push_str(self.media_exports);
        }
        let mut add = |slug: &str, body| {
            exports.push_str(&if ext == "ts" {
                format!("export {{ {slug} }} from './routes/{slug}';\n")
            } else {
                format!("from .routes.{slug} import {slug}\n")
            });
            files.insert(format!("routes/{slug}.{ext}"), body);
        };
        for route in &contract.routes {
            add(&route.live, (self.subscription)(route));
        }
        for group in &contract.groups {
            add(&group.slug, (self.group)(group));
        }
        for media in &contract.media {
            let slug = &media.slug;
            let path = quote(media.path);
            let field = quote(media.field);
            add(
                slug,
                if ext == "ts" {
                    format!("import {{ MediaRoute }} from '../media';\nexport const {slug} = new MediaRoute({path}, {field});\n")
                } else {
                    format!(
                        "from ..media import MediaRoute\n{slug} = MediaRoute({path}, {field})\n"
                    )
                },
            );
        }
        if ext == "py" {
            let names = exports
                .lines()
                .filter_map(|line| line.split_once(" import "))
                .flat_map(|(_, names)| names.split(", "))
                .map(quote)
                .collect::<Vec<_>>();
            exports.push_str(&format!(
                "\n__all__ = [\n    {},\n]\n",
                names.join(",\n    ")
            ));
        }
        files.insert(self.index.to_owned(), exports);
        files
    }
}
