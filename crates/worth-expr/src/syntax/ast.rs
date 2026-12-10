//! Arena syntax tree for parsed drafts.
//!
//! Children always precede their parent, so every pass can walk the arena in
//! index order without recursion, and tree depth is recorded per node.

use super::literal::DecimalText;
use crate::error::{Error, ExpressionResult, Resource};
use crate::source_map::SourceSpan;
use crate::width::u32_to_usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct NodeId(pub(crate) u32);

impl NodeId {
    pub(crate) fn index(self) -> usize {
        u32_to_usize(self.0)
    }
}

/// A `::`-separated name. Segments are ASCII identifiers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct QualifiedName(pub(crate) Vec<Box<str>>);

impl QualifiedName {
    pub(crate) fn single(&self) -> Option<&str> {
        match self.0.as_slice() {
            [only] => Some(only),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> String {
        self.0.join("::")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum UnaryOp {
    Not,
    Negate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum BinaryOp {
    Multiply,
    Divide,
    Remainder,
    Add,
    Subtract,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
    And,
    Or,
    Coalesce,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ComprehensionKind {
    Map,
    Filter,
    All,
    Any,
}

/// Authored type syntax. It resolves only against the admitted schema, so
/// a nominal name means the version the schema declares.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct TypeSyntax {
    pub(crate) name: QualifiedName,
    pub(crate) arguments: Vec<TypeArgument>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum TypeArgument {
    Type(TypeSyntax),
    Width(u32),
    /// `length * length / time`: each factor is a dimension name.
    Product(Vec<(bool, QualifiedName)>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum SyntaxNode {
    Bool(bool),
    Integer(u128),
    Float(DecimalText),
    String(Box<str>),
    Name(QualifiedName),
    Field {
        base: NodeId,
        field: Box<str>,
    },
    Comprehension {
        base: NodeId,
        kind: ComprehensionKind,
        binder: Box<str>,
        body: NodeId,
    },
    Unary {
        op: UnaryOp,
        operand: NodeId,
    },
    Binary {
        op: BinaryOp,
        left: NodeId,
        right: NodeId,
    },
    Conditional {
        condition: NodeId,
        then: NodeId,
        otherwise: NodeId,
    },
    Let {
        binder: Box<str>,
        value: NodeId,
        body: NodeId,
    },
    Call {
        function: QualifiedName,
        type_arguments: Vec<TypeArgument>,
        arguments: Vec<NodeId>,
    },
    None(TypeSyntax),
    List(Vec<NodeId>),
    Map(Vec<(NodeId, NodeId)>),
    Record {
        type_name: QualifiedName,
        fields: Vec<(Box<str>, NodeId)>,
    },
}

impl SyntaxNode {
    /// Children in authored evaluation order.
    pub(crate) fn children(&self) -> Vec<NodeId> {
        match self {
            Self::Bool(_) | Self::Integer(_) | Self::Float(_) | Self::String(_) => Vec::new(),
            Self::Name(_) | Self::None(_) => Vec::new(),
            Self::Field { base, .. } => vec![*base],
            Self::Comprehension { base, body, .. } => vec![*base, *body],
            Self::Unary { operand, .. } => vec![*operand],
            Self::Binary { left, right, .. } => vec![*left, *right],
            Self::Conditional {
                condition,
                then,
                otherwise,
            } => vec![*condition, *then, *otherwise],
            Self::Let { value, body, .. } => vec![*value, *body],
            Self::Call { arguments, .. } | Self::List(arguments) => arguments.clone(),
            Self::Map(entries) => entries.iter().flat_map(|(k, v)| [*k, *v]).collect(),
            Self::Record { fields, .. } => fields.iter().map(|(_, value)| *value).collect(),
        }
    }
}

/// A syntax arena with a single root. Nodes are in post-order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyntaxTree {
    nodes: Vec<SyntaxNode>,
    depths: Vec<u16>,
    spans: Vec<SourceSpan>,
}

impl SyntaxTree {
    pub(crate) fn new() -> Self {
        Self {
            nodes: Vec::new(),
            depths: Vec::new(),
            spans: Vec::new(),
        }
    }

    /// Appends a node whose children are already present, returning its id
    /// and depth. Callers enforce node-count and depth ceilings.
    pub(crate) fn push(
        &mut self,
        node: SyntaxNode,
        span: SourceSpan,
    ) -> ExpressionResult<(NodeId, u16)> {
        let mut deepest = None;
        for child in node.children() {
            let child_depth = self
                .depths
                .get(child.index())
                .copied()
                .ok_or_else(|| Error::invariant("a syntax child precedes its parent"))?;
            deepest = deepest.max(Some(child_depth));
        }
        let depth = deepest.map_or(1, |deepest| deepest.saturating_add(1));
        let id = u32::try_from(self.nodes.len())
            .map(NodeId)
            .map_err(|_| Error::resource(Resource::SyntaxNodes, u64::from(u32::MAX)))?;
        self.nodes.push(node);
        self.depths.push(depth);
        self.spans.push(span);
        Ok((id, depth))
    }

    pub(crate) fn node(&self, id: NodeId) -> ExpressionResult<&SyntaxNode> {
        self.nodes
            .get(id.index())
            .ok_or_else(|| Error::invariant("a syntax node id addresses its own tree"))
    }

    /// The root's depth; an empty tree has depth zero.
    pub(crate) fn depth(&self) -> u16 {
        self.depths.last().copied().unwrap_or(0)
    }

    pub(crate) fn span(&self, id: NodeId) -> Option<SourceSpan> {
        self.spans.get(id.index()).copied()
    }

    pub(crate) fn root(&self) -> Option<NodeId> {
        // `push` refuses ids beyond 32 bits, so every last index converts.
        self.nodes
            .len()
            .checked_sub(1)
            .and_then(|last| u32::try_from(last).ok())
            .map(NodeId)
    }

    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }
}
