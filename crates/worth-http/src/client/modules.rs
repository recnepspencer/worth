use super::{quote, typescript, ClientContract};
use std::collections::BTreeMap;

pub(super) fn emit(contract: &ClientContract<'_>) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut exports = String::from("export * from './runtime';\n");
    files.insert(
        "runtime.ts".into(),
        include_str!("runtime.ts").replace("\r\n", "\n"),
    );
    for route in &contract.routes {
        let types = files
            .entry(format!("types/{}.ts", route.entity))
            .or_default();
        let body = typescript::emit(route, types, &mut exports);
        files.insert(format!("routes/{}.ts", route.slug), body);
    }
    for route in &contract.actions {
        files.insert(
            format!("routes/{}.ts", route.slug),
            typescript::action(route, &mut exports),
        );
    }
    for (enabled, name, source) in [
        (
            !contract.routes.is_empty() || !contract.groups.is_empty(),
            "live",
            include_str!("live.ts"),
        ),
        (
            !contract.media.is_empty(),
            "media",
            include_str!("media.ts"),
        ),
    ] {
        if enabled {
            exports.push_str(&format!("export * from './{name}';\n"));
            files.insert(format!("{name}.ts"), source.replace("\r\n", "\n"));
        }
    }
    let mut add = |slug: &str, body| {
        exports.push_str(&format!("export {{ {slug} }} from './routes/{slug}';\n"));
        files.insert(format!("routes/{slug}.ts"), body);
    };
    for route in &contract.routes {
        add(&route.live, typescript::subscription(route));
    }
    for group in &contract.groups {
        add(&group.slug, typescript::group(group));
    }
    for media in &contract.media {
        let slug = &media.slug;
        let path = quote(media.path);
        let field = quote(media.field);
        add(slug,format!("import {{ MediaRoute }} from '../media';\nexport const {slug} = new MediaRoute({path}, {field});\n"));
    }
    files.insert("index.ts".into(), exports);
    files
}
