//! La disposition de l'arbre du projet en bulles, comme sur le croquis :
//!
//! ```text
//! [ main ]──╮
//!           ╰──( f1 )──╮
//!                      ├──( f1.1 )
//!                      ╰──( f1.2 )
//! ```
//!
//! Le calcul est séparé du dessin : c'est une fonction pure (des positions en
//! entrée de grille), facile à tester. Le dessin (`views/tree.rs`) convertit ces
//! positions en pixels et trace des courbes entre parent et enfant.

use rewind_core::BranchNode;

/// Une bulle placée sur la grille.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// Indice du nœud dans l'arbre reçu.
    pub index: usize,
    /// Colonne : la profondeur dans l'arbre.
    pub column: usize,
    /// Ligne : l'ordre d'affichage (un parent toujours au-dessus de ses enfants).
    pub row: usize,
    /// Indice du parent dans l'arbre reçu, `None` pour une racine.
    pub parent: Option<usize>,
}

/// Place chaque branche : sa colonne est sa profondeur, sa ligne son rang dans
/// l'arbre. Le parent d'un nœud est le dernier nœud vu juste au-dessus de lui avec
/// une profondeur de un de moins (l'arbre arrive déjà dans l'ordre parent → enfants).
pub fn layout(nodes: &[BranchNode]) -> Vec<Placed> {
    // `last_at_depth[d]` : le dernier nœud rencontré à la profondeur d.
    let mut last_at_depth: Vec<usize> = Vec::new();
    let mut placed = Vec::with_capacity(nodes.len());
    for (index, node) in nodes.iter().enumerate() {
        let depth = node.depth;
        let parent = depth
            .checked_sub(1)
            .and_then(|d| last_at_depth.get(d).copied());
        last_at_depth.truncate(depth);
        last_at_depth.push(index);
        placed.push(Placed {
            index,
            column: depth,
            row: index,
            parent,
        });
    }
    placed
}

#[cfg(test)]
mod tests {
    use rewind_core::{Branch, BranchNode};

    use super::*;

    fn node(name: &str, depth: usize) -> BranchNode {
        BranchNode {
            depth,
            branch: Branch {
                name: name.to_string(),
                parent: None,
                is_current: false,
                commit: String::new(),
                subject: String::new(),
                timestamp: 0,
                upstream: None,
                ahead: 0,
                behind: 0,
                merged_into: None,
            },
            is_last: false,
            ancestors_last: Vec::new(),
            archived: None,
        }
    }

    #[test]
    fn chaque_bulle_est_reliee_a_son_parent() {
        // main → f1 → (f1.1, f1.2) ; main → f2 : l'arbre du croquis.
        let nodes = [
            node("main", 0),
            node("f1", 1),
            node("f1.1", 2),
            node("f1.2", 2),
            node("f2", 1),
        ];
        let placed = layout(&nodes);
        let parents: Vec<Option<usize>> = placed.iter().map(|p| p.parent).collect();
        assert_eq!(parents, [None, Some(0), Some(1), Some(1), Some(0)]);
        let columns: Vec<usize> = placed.iter().map(|p| p.column).collect();
        assert_eq!(columns, [0, 1, 2, 2, 1], "une colonne par niveau");
        assert!(
            placed.windows(2).all(|w| w[0].row < w[1].row),
            "une ligne chacune"
        );
    }
}
