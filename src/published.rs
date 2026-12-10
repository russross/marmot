//! Canonical snapshot and its Merkle tree.
use crate::merkle::Tree;
use crate::wire::{Leaf, Root, Snapshot};

pub struct Published {
    #[cfg(feature = "grpc")]
    pub(crate) tree: Tree,
    snapshot: Snapshot,
}

impl Published {
    pub fn new(mut leaves: Vec<Leaf>) -> Result<Self, &'static str> {
        // The snapshot and tree are built together, so even a concurrent
        // publication cannot mix values from different revisions in one RPC.
        leaves.sort_by(|first, second| {
            first.path.as_ref().map(|path| &path.keys).cmp(&second.path.as_ref().map(|path| &path.keys))
        });
        let entries = leaves.iter().map(|leaf| {
            leaf.path
                .as_ref()
                .map(|path| (path.keys.clone(), leaf.value.clone()))
                .ok_or("snapshot leaf is missing a path")
        });
        let tree = Tree::build(entries.collect::<Result<Vec<_>, _>>()?)?;
        let root = Some(Root { hash: tree.root().to_vec() });
        Ok(Self {
            #[cfg(feature = "grpc")]
            tree,
            snapshot: Snapshot { root, leaves },
        })
    }

    pub(crate) fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    #[cfg(feature = "grpc")]
    pub(crate) fn root(&self) -> Root {
        Root { hash: self.tree.root().to_vec() }
    }
}
