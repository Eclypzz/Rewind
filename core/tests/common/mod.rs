//! Outils partagés par les tests d'intégration.
//! (Le dossier `common/mod.rs` n'est pas compilé comme un test à part.)

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use rewind_core::{FileEntry, Repo};

/// Crée un dossier temporaire unique.
pub fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "rewind-test-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Lance une commande Git de préparation et renvoie sa sortie.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?} a échoué : {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Crée un dépôt vide avec une configuration de test locale.
pub fn new_repo(label: &str) -> PathBuf {
    let dir = temp_dir(label);
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.name", "Test"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "commit.gpgsign", "false"]);
    git(&dir, &["config", "core.autocrlf", "false"]);
    dir
}

/// Crée un dépôt « distant » (comme GitHub, mais sur le disque) qui contient
/// un premier commit, et renvoie son chemin.
pub fn remote_with_commit(label: &str) -> PathBuf {
    let remote = temp_dir(&format!("{label}-distant"));
    git(&remote, &["init", "-q", "--bare", "-b", "main"]);
    let seed = repo_with_commit(&format!("{label}-graine"));
    git(
        &seed,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&seed, &["push", "-q", "-u", "origin", "main"]);
    cleanup(seed);
    remote
}

/// Clone le dépôt distant : chaque clone joue le rôle d'un développeur.
pub fn clone_of(remote: &Path, label: &str) -> PathBuf {
    let dir = temp_dir(label);
    git(&dir, &["clone", "-q", remote.to_str().unwrap(), "."]);
    git(&dir, &["config", "user.name", "Test"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "commit.gpgsign", "false"]);
    git(&dir, &["config", "core.autocrlf", "false"]);
    dir
}

/// Ajoute un fichier et le commite.
pub fn commit_file(dir: &Path, file: &str, content: &str, message: &str) {
    write(dir, file, content);
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// Crée un dépôt avec un premier commit contenant `a.txt` = "v1".
pub fn repo_with_commit(label: &str) -> PathBuf {
    let dir = new_repo(label);
    write(&dir, "a.txt", "v1");
    git(&dir, &["add", "a.txt"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    dir
}

pub fn write(dir: &Path, file: &str, content: &str) {
    fs::write(dir.join(file), content).unwrap();
}

pub fn read(dir: &Path, file: &str) -> String {
    fs::read_to_string(dir.join(file)).unwrap()
}

pub fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

/// Retrouve un fichier dans le statut actuel.
pub fn entry(repo: &Repo, path: &str) -> FileEntry {
    repo.status()
        .unwrap()
        .files
        .into_iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("{path} absent du statut"))
}

pub fn cleanup(dir: PathBuf) {
    fs::remove_dir_all(dir).ok();
}
