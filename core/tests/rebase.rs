//! V2 — Le rebase annulable : rejouer les commits de la branche actuelle
//! par-dessus une autre branche.

mod common;

use common::*;
use rewind_core::Repo;

/// f1 a deux commits ; pendant ce temps, main a avancé d'un commit.
fn repo_to_rebase(label: &str, conflict: bool) -> (std::path::PathBuf, Repo) {
    let dir = repo_with_commit(label);
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.switch_branch("f1").unwrap();
    commit_file(&dir, "f1a.txt", "a", "Premier commit de f1");
    if conflict {
        commit_file(&dir, "a.txt", "version de f1", "a.txt sur f1");
    } else {
        commit_file(&dir, "f1b.txt", "b", "Second commit de f1");
    }
    git(&dir, &["switch", "-q", "main"]);
    if conflict {
        commit_file(&dir, "a.txt", "version de main", "a.txt sur main");
    } else {
        commit_file(&dir, "main.txt", "m", "Nouveauté de main");
    }
    git(&dir, &["switch", "-q", "f1"]);
    (dir, repo)
}

#[test]
fn rebaser_rejoue_les_commits_et_s_annule() {
    let (dir, repo) = repo_to_rebase("rebasesimple", false);
    let before = head(&dir);

    let preview = repo.rebase_preview("main").unwrap();
    assert_eq!(
        preview.commits,
        ["Premier commit de f1", "Second commit de f1"]
    );
    assert!(preview.likely_conflicts.is_empty());

    let description = repo.rebase("main").unwrap();
    assert_eq!(description, "Rebaser f1 sur main");
    assert!(
        git(&dir, &["merge-base", "--is-ancestor", "main", "f1"]).is_empty(),
        "f1 part maintenant du dernier commit de main"
    );
    assert_eq!(git(&dir, &["rev-list", "--count", "main..f1"]), "2");
    assert_eq!(read(&dir, "main.txt"), "m");
    assert_eq!(read(&dir, "f1b.txt"), "b");

    repo.undo_last().unwrap();
    assert_eq!(head(&dir), before, "u remet les commits d'origine");
    cleanup(dir);
}

#[test]
fn un_rebase_en_conflit_est_refuse_et_rien_n_est_touche() {
    let (dir, repo) = repo_to_rebase("rebaseconflit", true);
    let before = head(&dir);

    let preview = repo.rebase_preview("main").unwrap();
    assert_eq!(preview.likely_conflicts, ["a.txt"]);

    let error = repo.rebase("main").unwrap_err().to_string();
    assert!(error.contains("a.txt"), "reçu : {error}");
    assert!(
        error.contains("fusion"),
        "une alternative est proposée : {error}"
    );
    assert_eq!(head(&dir), before);
    assert!(
        !dir.join(".git/rebase-merge").exists(),
        "aucun rebase à moitié fait"
    );
    assert!(!dir.join(".git/rebase-apply").exists());
    assert!(repo
        .journal()
        .unwrap()
        .iter()
        .all(|e| !e.description.contains("Rebaser")));
    cleanup(dir);
}

#[test]
fn l_apercu_previent_si_les_commits_ont_deja_ete_envoyes() {
    let remote = remote_with_commit("rebaseenvoye");
    let alice = clone_of(&remote, "rebaseenvoye-alice");
    let repo = Repo::discover(&alice).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.switch_branch("f1").unwrap();
    commit_file(&alice, "f1.txt", "x", "Travail de f1");
    repo.push().unwrap();
    git(&alice, &["switch", "-q", "main"]);
    commit_file(&alice, "main.txt", "m", "Nouveauté de main");
    git(&alice, &["switch", "-q", "f1"]);

    assert!(repo.rebase_preview("main").unwrap().already_pushed);
    for dir in [remote, alice] {
        cleanup(dir);
    }
}

#[test]
fn rien_a_rebaser_quand_la_branche_est_deja_a_jour() {
    let dir = repo_with_commit("rebaseajour");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.switch_branch("f1").unwrap();
    commit_file(&dir, "f1.txt", "x", "Travail de f1");

    assert!(repo.rebase_preview("main").unwrap().up_to_date);
    assert_eq!(
        repo.rebase("main").unwrap(),
        "f1 part déjà du dernier commit de main"
    );
    cleanup(dir);
}
