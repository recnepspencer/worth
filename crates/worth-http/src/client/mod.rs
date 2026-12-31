//! A closed plan over the router's mounted wire codecs.
mod directory;
mod modules;
mod openapi;
mod python;
mod typescript;

use crate::codec::{ActionShape, PageShape, Projection, Scalar, Unsupported};
use crate::ClientContractError;
pub use directory::SyncReport;
use openapi::quote;
use std::collections::{BTreeMap, BTreeSet};
use worth_query_decl::lowering::Derivation;
use worth_query_host::Domain;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientTarget {
    OpenApi,
    TypeScript,
    Python,
}

#[derive(Debug)]
struct Operation<'a> {
    path: &'static str,
    slug: String,
    entity: String,
    projection: &'a PageShape,
    live: String,
}

#[derive(Debug)]
struct Post<'a> {
    path: &'static str,
    slug: String,
    shape: &'a ActionShape,
}

#[derive(Debug)]
struct Group {
    path: &'static str,
    slug: String,
    key: Scalar,
}

#[derive(Debug)]
struct Media {
    path: &'static str,
    slug: String,
    field: &'static str,
}

enum Mounted<'a> {
    Get(&'a PageShape),
    Group(Scalar),
    Blob(&'static str),
    Post(&'a ActionShape),
}

#[derive(Debug)]
pub struct ClientContract<'a> {
    routes: Vec<Operation<'a>>,
    actions: Vec<Post<'a>>,
    groups: Vec<Group>,
    media: Vec<Media>,
    digest: [u8; 32],
}

#[derive(Debug, Eq, PartialEq)]
pub struct ClientBundle {
    files: BTreeMap<String, String>,
    digest: [u8; 32],
}

impl ClientBundle {
    /// Deterministic relative paths and UTF-8 file contents, excluding sync metadata.
    pub fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }
}

fn slug(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("_")
}

fn count(len: usize) -> Result<u64, ClientContractError> {
    u64::try_from(len).map_err(|_| ClientContractError::Encoding)
}

fn texts(derivation: Derivation, fields: &[&str]) -> Derivation {
    fields
        .iter()
        .fold(derivation, |d, field| d.framed(field.as_bytes()))
}

fn record(d: Derivation, fields: &[(&str, Scalar)]) -> Result<Derivation, ClientContractError> {
    let counted = d.u64(count(fields.len())?);
    Ok(fields.iter().fold(counted, |d, (key, kind)| {
        texts(d, &[key, &format!("{kind:?}")])
    }))
}

/// Every name, path and field type a generated client depends on, each one
/// length-framed and every list counted, so no two plans share a digest.
fn digest(
    routes: &[Operation<'_>],
    actions: &[Post<'_>],
    groups: &[Group],
    media: &[Media],
) -> Result<[u8; 32], ClientContractError> {
    let mut d = Derivation::new(Domain::HttpRepresentation)
        .framed(b"worth.http.client.v2")
        .u64(count(routes.len())?);
    for route in routes {
        let page = [
            route.path,
            &route.slug,
            &route.entity,
            route.projection.entity,
        ];
        d = record(texts(d, &page), &route.projection.fields)?.framed(route.live.as_bytes());
    }
    d = d.u64(count(actions.len())?);
    for action in actions {
        let head = texts(d, &[action.path, &action.slug]);
        d = record(record(head, &action.shape.input)?, &action.shape.output)?;
    }
    d = d.u64(count(groups.len())?);
    for group in groups {
        d = texts(d, &[group.path, &group.slug, &format!("{:?}", group.key)]);
    }
    d = d.u64(count(media.len())?);
    for item in media {
        d = texts(d, &[item.path, &item.slug, item.field]);
    }
    Ok(d.finish())
}

pub(crate) fn digest_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            out.push_str(&format!("{byte:02x}"));
            out
        })
}

fn validate<'a>(
    method: &'static str,
    path: &'static str,
    mount: Result<Mounted<'a>, &Unsupported>,
) -> Result<Mounted<'a>, ClientContractError> {
    let mount = mount.map_err(|why| match why {
        Unsupported::Codec => ClientContractError::UnsupportedCodec {
            method,
            path,
            reason: "expected a describable JSON codec",
        },
        Unsupported::Shape(reason) => ClientContractError::UnsupportedShape {
            method,
            path,
            reason,
        },
    })?;
    if path.starts_with("//")
        || path.contains(['\\', '{', '}'])
        || !path.bytes().all(|b| b.is_ascii_graphic())
        || path.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err(ClientContractError::UnsupportedShape {
            method,
            path,
            reason: "expected a literal HTTP path",
        });
    }
    let unique = |fields: &[(&'static str, Scalar)]| {
        let mut names = BTreeSet::new();
        for &(name, _) in fields {
            if !names.insert(name) {
                return Err(ClientContractError::NameCollision {
                    method,
                    path,
                    reason: name.to_owned(),
                });
            }
        }
        Ok(())
    };
    match mount {
        Mounted::Group(_) | Mounted::Blob(_) => {}
        Mounted::Get(projection) => unique(&projection.fields)?,
        Mounted::Post(shape) => {
            unique(&shape.input)?;
            unique(&shape.output)?;
        }
    }
    Ok(mount)
}

#[derive(Default)]
struct Names {
    exports: BTreeSet<String>,
    entities: BTreeMap<String, &'static str>,
}

impl Names {
    fn claim(
        &mut self,
        prefix: &str,
        path: &'static str,
        suffixes: &[&str],
        method: &'static str,
    ) -> Result<String, ClientContractError> {
        let op = format!("{prefix}_{}", slug(path));
        for suffix in suffixes {
            let export = format!("{op}{suffix}");
            if !self.exports.insert(export.clone()) {
                return Err(ClientContractError::NameCollision {
                    method,
                    path,
                    reason: export,
                });
            }
        }
        Ok(op)
    }

    fn page<'a>(
        &mut self,
        path: &'static str,
        projection: &'a PageShape,
    ) -> Result<Operation<'a>, ClientContractError> {
        let slug = self.claim("get", path, &["", "_row", "_path"], "GET")?;
        let live = self.claim("live", path, &[""], "GET")?;
        let entity = python::module_name(self::slug(projection.entity));
        if entity.is_empty()
            || self
                .entities
                .insert(entity.clone(), projection.entity)
                .is_some_and(|prev| prev != projection.entity)
        {
            return Err(ClientContractError::NameCollision {
                method: "GET",
                path,
                reason: entity,
            });
        }
        Ok(Operation {
            path,
            slug,
            entity,
            projection,
            live,
        })
    }
}

impl<'a> ClientContract<'a> {
    pub(crate) fn new(
        queries: impl Iterator<Item = (&'static str, Result<&'a Projection, &'a Unsupported>)>,
        actions: impl Iterator<Item = (&'static str, Option<&'a ActionShape>)>,
        other: impl Iterator<Item = (&'static str, &'static str, Option<&'static str>)>,
    ) -> Result<Self, ClientContractError> {
        let mut mounted = BTreeMap::new();
        for (path, projection) in queries {
            mounted.insert(
                ("GET", path),
                projection.map(|shape| match shape {
                    Projection::Page(page) => Mounted::Get(page),
                    Projection::Group(key) => Mounted::Group(*key),
                }),
            );
        }
        for (path, shape) in actions {
            mounted.insert(
                ("POST", path),
                shape.map(Mounted::Post).ok_or(&Unsupported::Codec),
            );
        }
        for (method, path, field) in other {
            mounted.insert(
                (method, path),
                field.map(Mounted::Blob).ok_or(&Unsupported::Codec),
            );
        }
        let mut names = Names::default();
        let mut routes = Vec::new();
        let mut actions = Vec::new();
        let mut groups = Vec::new();
        let mut media = Vec::new();
        for ((method, path), mount) in mounted {
            match validate(method, path, mount)? {
                Mounted::Get(page) => routes.push(names.page(path, page)?),
                Mounted::Group(key) => groups.push(Group {
                    path,
                    slug: names.claim("live", path, &[""], method)?,
                    key,
                }),
                Mounted::Blob(field) => media.push(Media {
                    path,
                    slug: names.claim("media", path, &[""], method)?,
                    field,
                }),
                Mounted::Post(shape) => actions.push(Post {
                    path,
                    slug: names.claim("post", path, &["", "_input", "_output", "_path"], method)?,
                    shape,
                }),
            }
        }
        let digest = digest(&routes, &actions, &groups, &media)?;
        Ok(Self {
            routes,
            actions,
            groups,
            media,
            digest,
        })
    }

    pub fn contract_digest(&self) -> [u8; 32] {
        self.digest
    }

    pub fn plan(&self, target: ClientTarget) -> Result<ClientBundle, ClientContractError> {
        if target == ClientTarget::TypeScript {
            let queries = self.routes.iter().flat_map(|route| {
                route
                    .projection
                    .fields
                    .iter()
                    .map(|&(field, kind)| ("GET", route.path, field, kind))
            });
            let actions = self.actions.iter().flat_map(|route| {
                route
                    .shape
                    .input
                    .iter()
                    .chain(&route.shape.output)
                    .map(|&(field, kind)| ("POST", route.path, field, kind))
            });
            let keys = self
                .groups
                .iter()
                .map(|group| ("WS", group.path, "key", group.key));
            for (method, path, field, scalar) in queries.chain(actions).chain(keys) {
                if matches!(
                    scalar,
                    Scalar::Signed | Scalar::Unsigned | Scalar::Timestamp
                ) {
                    return Err(ClientContractError::LossyNumber {
                        method,
                        path,
                        reason: field,
                    });
                }
            }
        }
        let files = match target {
            ClientTarget::OpenApi => {
                BTreeMap::from([("openapi.json".into(), openapi::document(self))])
            }
            ClientTarget::TypeScript => modules::TYPESCRIPT.emit(self),
            ClientTarget::Python => modules::PYTHON.emit(self),
        };
        Ok(ClientBundle {
            files,
            digest: self.digest,
        })
    }
}
