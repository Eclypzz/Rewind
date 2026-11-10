//! Tests d'intégration : on crée de vrais dépôts Git temporaires
//! et on vérifie que rewind lit correctement leur état.

mod common;

use std::fs;

use common::*;
use rewind_core::{Change, GitError, Repo};

#[test]
fn depot_vide() {
    let dir = new_repo("vide");
    let status = Repo::discover(&dir).unwrap().status().unwrap();
    assert_eq!(status.branch.head, "main");
    assert_eq!(status.branch.oid, None, "aucun commit encore");
    assert!(status.is_clean());
    cleanup(dir);
}

#[test]
fn depot_avec_modifications() {
    let dir = repo_with_commit("modifs");
    write(&dir, "a.txt", "v2"); // modifié, non indexé
    write(&dir, "b.txt", "nouveau");
    git(&dir, &["add", "b.txt"]); // indexé
    write(&dir, "c.txt", "brouillon"); // non suivi

    let repo = Repo::discover(&dir).unwrap();
    let status = repo.status().unwrap();

    assert!(status.branch.oid.is_some());

    let staged: Vec<_> = status.staged().collect();
    assert_eq!(staged.len(), 1);
    assert_eq!(staged[0].path, "b.txt");
    assert_eq!(staged[0].index, Some(Change::Added));

    let unstaged: Vec<_> = status.unstaged().collect();
    assert_eq!(unstaged.len(), 1);
    assert_eq!(unstaged[0].path, "a.txt");
    assert_eq!(unstaged[0].worktree, Some(Change::Modified));

    assert_eq!(status.untracked().next().unwrap().path, "c.txt");
    cleanup(dir);
}

#[test]
fn trouve_la_racine_depuis_un_sous_dossier() {
    let dir = new_repo("sousdossier");
    let sub = dir.join("src").join("module");
    fs::create_dir_all(&sub).unwrap();
    let repo = Repo::discover(&sub).unwrap();
    assert_eq!(
        repo.root().canonicalize().unwrap(),
        dir.canonicalize().unwrap()
    );
    cleanup(dir);
}

#[test]
fn refuse_un_dossier_hors_depot() {
    let dir = temp_dir("pasdepot");
    match Repo::discover(&dir) {
        Err(GitError::NotARepository(_)) => {}
        Err(other) => panic!("mauvaise erreur : {other}"),
        Ok(_) => panic!("aurait dû échouer"),
    }
    cleanup(dir);
}
