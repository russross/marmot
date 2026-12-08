//! A snapshot projection keyed by hierarchical paths.
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Hash = [u8; 32];

pub struct Tree {
    root: Node,
}

struct Node {
    hash: Hash,
    content: Content,
}

enum Content {
    Branch(BTreeMap<Vec<u8>, Node>),
    Leaf(Vec<u8>),
}

/// A node response contains enough information to verify its hash independently.
#[derive(Debug, PartialEq, Eq)]
pub enum NodeView<'a> {
    Branch(Vec<(&'a [u8], Hash)>),
    Leaf(&'a [u8]),
}

impl Tree {
    /// Paths and values are supplied by the scheduling model's canonical encoder.
    /// Reject duplicate paths and branches that would also have a leaf value.
    pub fn build(leaves: impl IntoIterator<Item = (Vec<Vec<u8>>, Vec<u8>)>) -> Result<Self, &'static str> {
        let mut root = Builder::default();
        for (path, value) in leaves {
            let (last, parents) = path.split_last().ok_or("empty Merkle leaf path")?;
            let mut branch = &mut root;
            for key in parents {
                if branch.leaves.contains_key(key) {
                    return Err("Merkle path crosses a leaf");
                }
                branch = branch.branches.entry(key.clone()).or_default();
            }
            if branch.branches.contains_key(last) || branch.leaves.contains_key(last) {
                return Err("duplicate Merkle path");
            }
            branch.leaves.insert(last.clone(), value);
        }
        Ok(Self { root: root.finish() })
    }

    pub fn root(&self) -> Hash {
        self.root.hash
    }

    pub fn node(&self, path: &[Vec<u8>]) -> Option<NodeView<'_>> {
        let mut node = &self.root;
        for key in path {
            let Content::Branch(children) = &node.content else {
                return None;
            };
            node = children.get(key)?;
        }
        Some(node.view())
    }
}

impl NodeView<'_> {
    /// Version and node kind precede the length-delimited payload.
    pub fn hash(&self) -> Hash {
        let mut digest = Sha256::new();
        digest.update(b"marmot-merkle-v1");
        match self {
            Self::Leaf(value) => {
                digest.update([0]);
                digest.update((value.len() as u64).to_be_bytes());
                digest.update(value);
            }
            Self::Branch(children) => {
                digest.update([1]);
                digest.update((children.len() as u64).to_be_bytes());
                for (key, hash) in children {
                    digest.update((key.len() as u64).to_be_bytes());
                    digest.update(key);
                    digest.update(hash);
                }
            }
        }
        digest.finalize().into()
    }
}

impl Node {
    fn new(content: Content) -> Self {
        let mut node = Self { hash: [0; 32], content };
        node.hash = node.view().hash();
        node
    }

    fn view(&self) -> NodeView<'_> {
        match &self.content {
            Content::Branch(children) => {
                NodeView::Branch(children.iter().map(|(key, node)| (key.as_slice(), node.hash)).collect())
            }
            Content::Leaf(value) => NodeView::Leaf(value),
        }
    }
}

#[derive(Default)]
struct Builder {
    branches: BTreeMap<Vec<u8>, Builder>,
    leaves: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl Builder {
    fn finish(self) -> Node {
        let branches = self.branches.into_iter().map(|(key, branch)| (key, branch.finish()));
        let leaves = self.leaves.into_iter().map(|(key, bytes)| (key, Node::new(Content::Leaf(bytes))));
        Node::new(Content::Branch(branches.chain(leaves).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_are_order_independent_and_expose_deletions() {
        let faculty = (vec![b"computing".to_vec(), b"faculty".to_vec()], b"Ada".to_vec());
        let course = (vec![b"computing".to_vec(), b"course".to_vec()], b"CS101".to_vec());
        let full = Tree::build([faculty.clone(), course.clone()]).unwrap();
        assert_eq!(full.root(), Tree::build([course, faculty.clone()]).unwrap().root());
        assert_eq!(full.root(), full.node(&[]).unwrap().hash());
        let reduced = Tree::build([faculty]).unwrap();
        assert_ne!(full.root(), reduced.root());
        assert!(reduced.node(&[b"computing".to_vec(), b"course".to_vec()]).is_none());
    }
}
