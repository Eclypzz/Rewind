//! V2 — Le cycle de vie des branches : statut dans l'arbre, et une branche
//! supprimée qui reste sur la carte du projet.

mod common;

use common::*;
use rewind_core::Repo;

/// f1 (fusionnée dans main) et f2 (jamais fusionnée), chacune avec un commit.
fn repo_with_features(label: &str) -> (std::path::PathBuf, Repo) {
    let dir = repo_with_commit(label);
    let repo = Repo::discover(&dir).unwrap();
    for name in ["f1", "f2"] {
        repo.create_branch(name, "main").unwrap();
        git(&dir, &["switch", "-q", name]);
        commit_file(
            &dir,
            &format!("{name}.txt"),
            name,
            &format!("Travail de {name}"),
        );
        git(&dir, &["switch", "-q", "main"]);
    }
    repo.merge("f1").unwrap();
    (dir, repo)
}

#[test]
fn une_branche_fusionnee_est_signalee() {
    let (dir, repo) = repo_with_features("cyclefusion");
    let branches = repo.branches().unwrap();
    let status = |name: &str| {
        branches
            .iter()
            .find(|b| b.name == name)
            .unwrap()
            .merged_into
            .clone()
    };
    assert_eq!(status("f1").as_deref(), Some("main"));
    assert_eq!(status("f2"), None, "f2 a du travail que main n'a pas");
    assert_eq!(status("main"), None);
    cleanup(dir);
}

#[test]
fn une_branche_supprimee_reste_sur_la_carte() {
    let (dir, repo) = repo_with_features("cyclecarte");
    repo.delete_branch("f1").unwrap();
    repo.delete_branch("f2").unwrap();

    let tree = repo.branch_tree().unwrap();
    let ghost = |name: &str| {
        tree.iter()
            .find(|n| n.branch.name == name)
            .and_then(|n| n.archived.clone())
            .unwrap_or_else(|| panic!("{name} doit rester sur la carte"))
    };
    let f1 = ghost("f1");
    assert!(f1.merged, "son travail est dans main : fusionnée");
    assert_eq!(f1.parent.as_deref(), Some("main"));
    assert!(!ghost("f2").merged, "supprimée sans fusion : abandonnée");
    assert_eq!(
        tree.iter().find(|n| n.branch.name == "f1").unwrap().depth,
        1,
        "toujours sous son parent"
    );
    cleanup(dir);
}

#[test]
fn recreer_une_branche_depuis_la_carte() {
    let (dir, repo) = repo_with_features("cyclerecreer");
    let f2_tip = git(&dir, &["rev-parse", "f2"]);
    repo.delete_branch("f2").unwrap();

    repo.restore_archived("f2").unwrap();
    assert_eq!(git(&dir, &["rev-parse", "f2"]), f2_tip);
    let tree = repo.branch_tree().unwrap();
    let f2 = tree.iter().find(|n| n.branch.name == "f2").unwrap();
    assert!(f2.archived.is_none(), "de nouveau une vraie branche");
    assert_eq!(f2.branch.parent.as_deref(), Some("main"));
    cleanup(dir);
}

#[test]
fn retirer_une_branche_de_la_carte() {
    let (dir, repo) = repo_with_features("cycleoublier");
    repo.delete_branch("f1").unwrap();
    repo.forget_archived("f1").unwrap();
    assert!(!repo
        .branch_tree()
        .unwrap()
        .iter()
        .any(|n| n.branch.name == "f1"));
    cleanup(dir);
}

#[test]
fn une_branche_supprimee_hors_de_rewind_devient_un_fantome() {
    let dir = repo_with_commit("cyclehors");
    let repo = Repo::discover(&dir).unwrap();
    // Tout se passe dans un terminal, sans rewind.
    git(&dir, &["switch", "-q", "-c", "f9"]);
    commit_file(&dir, "f9.txt", "x", "Travail de f9");
    let f9_tip = head(&dir);
    git(&dir, &["switch", "-q", "main"]);
    git(&dir, &["branch", "-q", "-D", "f9"]);

    // rewind la retrouve lors de son rangement périodique.
    repo.sweep_shadows(1_800_000_000).unwrap();
    let ghost = repo
        .archived_branches()
        .unwrap()
        .into_iter()
        .find(|g| g.name == "f9")
        .expect("f9 doit réapparaître sur la carte");
    assert_eq!(ghost.commit, f9_tip, "avec son dernier commit");
    assert!(!ghost.merged, "son travail n'est nulle part : abandonnée");

    // Retirée de la carte : elle ne revient pas au rangement suivant.
    repo.forget_archived("f9").unwrap();
    repo.sweep_shadows(1_800_000_100).unwrap();
    assert!(!repo
        .archived_branches()
        .unwrap()
        .iter()
        .any(|g| g.name == "f9"));
    cleanup(dir);
}

#[test]
fn annuler_une_suppression_ne_laisse_pas_de_fantome_en_double() {
    let (dir, repo) = repo_with_features("cycleannuler");
    repo.delete_branch("f2").unwrap();
    repo.undo_last().unwrap();
    let tree = repo.branch_tree().unwrap();
    let f2: Vec<_> = tree.iter().filter(|n| n.branch.name == "f2").collect();
    assert_eq!(f2.len(), 1);
    assert!(f2[0].archived.is_none());
    cleanup(dir);
}
