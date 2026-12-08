//! The Cargo graph fields consumed by the boundary checker.
#[derive(Default)]
pub struct Metadata {
    pub packages: Vec<Package>,
    pub workspace_members: Vec<String>,
    pub resolve: Option<Resolve>,
}
#[derive(Default)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub manifest_path: String,
    pub dependencies: Vec<Dependency>,
    pub targets: Vec<Target>,
}
#[derive(Default)]
pub struct Dependency {
    pub name: String,
    pub path: Option<String>,
    pub kind: Option<String>,
    pub req: String,
    pub uses_default_features: bool,
    pub features: Vec<String>,
}
#[derive(Default)]
pub struct Target {
    pub name: String,
    pub kind: Vec<String>,
    pub src_path: String,
}
#[derive(Default)]
pub struct Resolve {
    pub nodes: Vec<Node>,
}
#[derive(Default)]
pub struct Node {
    pub id: String,
    pub deps: Vec<Edge>,
}
#[derive(Default)]
pub struct Edge {
    pub pkg: String,
    pub dep_kinds: Vec<Kind>,
}
#[derive(Default)]
pub struct Kind {
    pub kind: Option<String>,
}
