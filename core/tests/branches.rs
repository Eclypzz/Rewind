//! Branches : arbre, création, changement, renommage, suppression.
//! Toutes ces actions doivent rester annulables (règle d'or du SCOPE).

mod common;

use common::*;
use rewind_core::Repo;

/// Critère 3 du SCOPE : une branche supprimée peut être restaurée.
#[test]
fn supprimer_une_branche_est_annulable() {
    let dir = repo_with_commit("supprimer");
    git(&dir, &["switch", "-q", "-c", "f1"]);
    write(&dir, "f1.txt", "travail de f1");
    git(&dir, &["add", "f1.txt"]);
    git(&dir, &["commit", "-q", "-m", "Travail sur f1"]);
    let f1_tip = head(&dir);
    git(&dir, &["switch", "-q", "main"]);

    let repo = Repo::discover(&dir).unwrap();
    repo.delete_branch("f1").unwrap();
    assert!(!branch_exists(&dir, "f1"));

    repo.undo_last().unwrap();
    assert_eq!(
        git(&dir, &["rev-parse", "f1"]),
        f1_tip,
        "f1 revient sur son dernier commit"
    );
    cleanup(dir);
}

#[test]
fn creer_une_branche_retient_son_parent() {
    let dir = repo_with_commit("creer");
    let repo = Repo::discover(&dir).unwrap();

    let description = repo.create_branch("f1", "main").unwrap();
    assert_eq!(description, "Créer la branche f1 depuis main");
    assert_eq!(
        git(&dir, &["rev-parse", "f1"]),
        head(&dir),
        "f1 part du commit de main"
    );
    assert_eq!(
        repo.current_branch().as_deref(),
        Some("main"),
        "on reste sur main"
    );

    let branches = repo.branches().unwrap();
    let f1 = branches.iter().find(|b| b.name == "f1").unwrap();
    assert_eq!(f1.parent.as_deref(), Some("main"));
    assert!(!f1.is_current);
    let main = branches.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(main.parent, None, "main est la racine du projet");
    assert!(main.is_current);
    assert_eq!(main.subject, "init");

    repo.undo_last().unwrap();
    assert!(
        !branch_exists(&dir, "f1"),
        "annuler la création retire la branche"
    );
    cleanup(dir);
}

#[test]
fn l_arbre_suit_la_filiation_des_branches() {
    // Projet → F1 → (F1.1, F1.2), et F2 directement sous le projet.
    let dir = repo_with_commit("arbre");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.create_branch("f1.1", "f1").unwrap();
    repo.create_branch("f1.2", "f1").unwrap();
    repo.create_branch("f2", "main").unwrap();

    let tree: Vec<(usize, String)> = repo
        .branch_tree()
        .unwrap()
        .into_iter()
        .map(|node| (node.depth, node.branch.name))
        .collect();
    assert_eq!(
        tree,
        [
            (0, "main".to_string()),
            (1, "f1".to_string()),
            (2, "f1.1".to_string()),
            (2, "f1.2".to_string()),
            (1, "f2".to_string()),
        ]
    );
    cleanup(dir);
}

#[test]
fn devine_le_parent_d_une_branche_creee_hors_de_rewind() {
    let dir = repo_with_commit("deviner");
    git(&dir, &["branch", "f1", "main"]);
    git(&dir, &["branch", "f1.1", "f1"]);

    let repo = Repo::discover(&dir).unwrap();
    let branches = repo.branches().unwrap();
    let parent = |name: &str| {
        branches
            .iter()
            .find(|b| b.name == name)
            .unwrap()
            .parent
            .clone()
    };
    assert_eq!(parent("f1.1").as_deref(), Some("f1"));
    assert_eq!(parent("f1").as_deref(), Some("main"));
    cleanup(dir);
}

#[test]
fn refuse_un_nom_de_branche_invalide() {
    let dir = repo_with_commit("nominvalide");
    let repo = Repo::discover(&dir).unwrap();
    for name in ["", "-f", "a b", "a..b"] {
        assert!(
            repo.create_branch(name, "main").is_err(),
            "« {name} » doit être refusé"
        );
    }
    assert!(repo.journal().unwrap().is_empty());
    cleanup(dir);
}

/// Critère 4 du SCOPE : changer de branche avec du travail en cours ne perd rien.
#[test]
fn changer_de_branche_garde_le_travail_en_cours() {
    let dir = repo_with_commit("changer");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    write(&dir, "a.txt", "v2 en cours");
    write(&dir, "notes.txt", "brouillon");

    let description = repo.switch_branch("f1").unwrap();
    assert_eq!(description, "Aller sur la branche f1");
    assert_eq!(repo.current_branch().as_deref(), Some("f1"));
    assert_eq!(read(&dir, "a.txt"), "v2 en cours", "le travail suit sur f1");
    assert_eq!(read(&dir, "notes.txt"), "brouillon");

    repo.undo_last().unwrap();
    assert_eq!(repo.current_branch().as_deref(), Some("main"));
    assert_eq!(read(&dir, "a.txt"), "v2 en cours");
    cleanup(dir);
}

#[test]
fn changer_de_branche_refuse_si_le_travail_serait_ecrase() {
    let dir = repo_with_commit("conflitbranche");
    git(&dir, &["switch", "-q", "-c", "f1"]);
    write(&dir, "a.txt", "version de f1");
    git(&dir, &["commit", "-q", "-am", "a.txt sur f1"]);
    git(&dir, &["switch", "-q", "main"]);
    write(&dir, "a.txt", "travail en cours sur main");

    let repo = Repo::discover(&dir).unwrap();
    let error = repo.switch_branch("f1").unwrap_err();
    assert!(
        error.to_string().contains("serait écrasé"),
        "message clair attendu, reçu : {error}"
    );
    assert_eq!(repo.current_branch().as_deref(), Some("main"));
    assert_eq!(read(&dir, "a.txt"), "travail en cours sur main");
    assert!(repo.journal().unwrap().is_empty());
    cleanup(dir);
}

#[test]
fn renommer_une_branche_garde_la_filiation() {
    let dir = repo_with_commit("renommer");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.create_branch("f1.1", "f1").unwrap();

    repo.rename_branch("f1", "connexion").unwrap();
    let parent = |name: &str| {
        repo.branches()
            .unwrap()
            .into_iter()
            .find(|b| b.name == name)
            .and_then(|b| b.parent)
    };
    assert_eq!(parent("connexion").as_deref(), Some("main"));
    assert_eq!(
        parent("f1.1").as_deref(),
        Some("connexion"),
        "l'enfant suit le renommage"
    );

    repo.undo_last().unwrap();
    assert!(branch_exists(&dir, "f1"));
    assert!(!branch_exists(&dir, "connexion"));
    assert_eq!(parent("f1").as_deref(), Some("main"));
    assert_eq!(
        parent("f1.1").as_deref(),
        Some("f1"),
        "l'annulation rétablit la filiation"
    );
    cleanup(dir);
}

/// Les versions d'une branche : ses commits depuis qu'elle est partie de son parent.
#[test]
fn versions_d_une_branche() {
    let dir = repo_with_commit("versions");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    git(&dir, &["switch", "-q", "f1"]);
    for (file, title) in [("b.txt", "Formulaire"), ("c.txt", "Validation")] {
        write(&dir, file, title);
        git(&dir, &["add", file]);
        git(&dir, &["commit", "-q", "-m", title]);
    }

    let versions = |name: &str, limit: usize| -> Vec<(usize, String)> {
        repo.branch_versions(name, limit)
            .unwrap()
            .into_iter()
            .map(|v| (v.number, v.subject))
            .collect()
    };
    assert_eq!(
        versions("f1", 50),
        [(1, "Formulaire".to_string()), (2, "Validation".to_string())],
        "seulement les commits propres à f1, du plus ancien au plus récent"
    );
    assert_eq!(versions("main", 50), [(1, "init".to_string())]);
    assert_eq!(
        versions("f1", 1),
        [(2, "Validation".to_string())],
        "la limite garde les plus récentes, avec leur vrai numéro"
    );
    cleanup(dir);
}

fn branch_exists(dir: &std::path::Path, name: &str) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "-q", "--verify", &format!("refs/heads/{name}")])
        .status()
        .unwrap()
        .success()
}
