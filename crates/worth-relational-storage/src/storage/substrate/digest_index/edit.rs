//! Path edits retain the original commitment on refusal.
use super::*;

type Request<'a> = Option<&'a worth_execution::ExecutionRequest<'a, 'a>>;

pub(super) fn apply(
    root: &mut Option<Arc<Node>>,
    key: u128,
    value: Option<[u8; 32]>,
    request: Request<'_>,
) -> Result<(), DigestIndexError> {
    let Some(node) = root else {
        if let Some(value) = value {
            *root = Some(leaf(key, value, request)?);
        }
        return Ok(());
    };
    let bit = (node.key ^ key).leading_zeros();
    if bit < node.bit {
        if let Some(value) = value {
            let mut children = [node.clone(), leaf(key, value, request)?];
            if direction(key, bit) == 0 {
                children.swap(0, 1);
            }
            *root = Some(Node::branch(bit, children).allocate(request)?);
        }
        return Ok(());
    }
    if node.bit == 128 {
        *root = value.map(|value| leaf(key, value, request)).transpose()?;
        return Ok(());
    }
    let children = node
        .children
        .as_ref()
        .ok_or(DigestIndexError::OpaqueBranch)?;
    let side = direction(key, node.bit);
    let mut changed = Some(children[side].clone());
    apply(&mut changed, key, value, request)?;
    if let Some(changed) = changed {
        let mut children = children.clone();
        children[side] = changed;
        let mut next = Node::branch(node.bit, children);
        if request.is_some() {
            *node = next.allocate(request)?;
        } else {
            let current = Arc::make_mut(node);
            next._memory = current._memory.take();
            *current = next;
        }
    } else {
        *root = Some(children[1 - side].clone());
    }
    Ok(())
}

fn leaf(key: u128, digest: [u8; 32], request: Request<'_>) -> Result<Arc<Node>, DigestIndexError> {
    Node {
        key,
        bit: 128,
        digest: OnceLock::from(hash(1, &[&key.to_be_bytes(), &digest])),
        children: None,
        nodes: 1,
        _memory: None,
    }
    .allocate(request)
}
