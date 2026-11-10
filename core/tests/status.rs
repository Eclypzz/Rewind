//! Tests d'intégration : on crée de vrais dépôts Git temporaires
//! et on vérifie que rewind lit correctement leur état.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use rewind_core::{Change, GitError, Repo};

/// Crée un dossier temporaire unique.
fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("rewind-test-{label}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Lance une commande Git de préparation (identité de test, pas de signature).
fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(status.status.success(), "git {args:?} a échoué : {}", String::from_utf8_lossy(&status.stderr));
}

fn new_repo(label: &str) -> PathBuf {
    let dir = temp_dir(label);
    git(&dir, &["init", "-b", "main"]);
    dir
}

#[test]
fn depot_vide() {
    let dir = new_repo("vide");
    let status = Repo::discover(&dir).unwrap().status().unwrap();
    assert_eq!(status.branch.head, "main");
    assert_eq!(status.branch.oid, None, "aucun commit encore");
    assert!(status.is_clean());
    fs::remove_dir_all(dir).ok();
}

#[test]
fn depot_avec_modifications() {
    let dir = new_repo("modifs");
    fs::write(dir.join("a.txt"), "v1").unwrap();
    git(&dir, &["add", "a.txt"]);
    git(&dir, &["commit", "-m", "init"]);

    fs::write(dir.join("a.txt"), "v2").unwrap(); // modifié, non indexé
    fs::write(dir.join("b.txt"), "nouveau").unwrap();
    git(&dir, &["add", "b.txt"]); // indexé
    fs::write(dir.join("c.txt"), "brouillon").unwrap(); // non suivi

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
    fs::remove_dir_all(dir).ok();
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
    fs::remove_dir_all(dir).ok();
}

#[test]
fn refuse_un_dossier_hors_depot() {
    let dir = temp_dir("pasdepot");
    match Repo::discover(&dir) {
        Err(GitError::NotARepository(_)) => {}
        Err(other) => panic!("mauvaise erreur : {other}"),
        Ok(_) => panic!("aurait dû échouer"),
    }
    fs::remove_dir_all(dir).ok();
}
