//! Un commit déjà envoyé ne s'annule pas en le retirant de la branche (elle
//! divergerait du dépôt distant) : rewind le refuse et propose de le défaire par
//! un nouveau commit inverse (`git revert`), qu'il suffit ensuite d'envoyer.

mod common;

use common::*;
use rewind_core::{GitError, Repo};

/// Un clone avec un commit « Ajout de b » fait avec rewind, puis envoyé.
fn pushed_commit(label: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let remote = remote_with_commit(label);
    let dir = clone_of(&remote, &format!("{label}-clone"));
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "b.txt", "travail envoyé");
    repo.stage_all().unwrap();
    repo.commit("Ajout de b").unwrap();
    git(&dir, &["push", "-q"]);
    (remote, dir)
}

#[test]
fn annuler_un_commit_deja_envoye_est_refuse_et_propose_le_revert() {
    let (remote, dir) = pushed_commit("revertrefus");
    let repo = Repo::discover(&dir).unwrap();
    let before = head(&dir);

    let Err(GitError::AlreadyPushed(commits)) = repo.undo_last() else {
        panic!("l'annulation d'un commit envoyé doit être refusée");
    };
    // `std::slice::from_ref` : une liste d'un seul élément, sans copier le texte.
    assert_eq!(
        commits,
        std::slice::from_ref(&before),
        "le commit envoyé est désigné"
    );
    assert_eq!(head(&dir), before, "rien n'a bougé");
    let message = GitError::AlreadyPushed(commits.clone()).to_string();
    assert!(message.contains("déjà envoyé"), "{message}");

    // Le revert : un nouveau commit qui défait le travail, l'historique est gardé.
    let preview = repo.preview_revert(&commits).unwrap();
    assert_eq!(preview.commits[0].1, "Ajout de b");
    assert_eq!(preview.files, ["b.txt"]);
    let description = repo.revert_commits(&commits).unwrap();
    assert!(description.contains("Ajout de b"), "{description}");
    assert!(!dir.join("b.txt").exists(), "le travail est défait");
    assert_ne!(head(&dir), before, "par un nouveau commit");
    git(&dir, &["merge-base", "--is-ancestor", &before, "HEAD"]);
    assert!(git(&dir, &["status", "--porcelain"]).is_empty());

    // Le revert n'est pas encore envoyé : lui s'annule normalement.
    repo.undo_last().unwrap();
    assert_eq!(read(&dir, "b.txt"), "travail envoyé");
    cleanup(dir);
    cleanup(remote);
}

#[test]
fn un_commit_pas_encore_envoye_s_annule_normalement() {
    let dir = repo_with_commit("revertlocal");
    let repo = Repo::discover(&dir).unwrap();
    let before = head(&dir);
    write(&dir, "b.txt", "local");
    repo.stage_all().unwrap();
    repo.commit("Ajout de b").unwrap();

    repo.undo_last().unwrap();
    assert_eq!(head(&dir), before);
    cleanup(dir);
}

#[test]
fn revenir_en_arriere_ou_sur_un_ancien_commit_est_protege_aussi() {
    let (remote, dir) = pushed_commit("revertretour");
    let repo = Repo::discover(&dir).unwrap();
    let journal = repo.journal().unwrap();

    // « Revenir juste avant » l'ajout de b (depuis la chronologie).
    let first = &journal[0];
    assert!(matches!(
        repo.rewind_to(first),
        Err(GitError::AlreadyPushed(_))
    ));
    // « Revenir ici » sur le commit d'avant (depuis l'historique Git).
    let parent = git(&dir, &["rev-parse", "HEAD~1"]);
    assert!(matches!(
        repo.reset_to_commit(&parent),
        Err(GitError::AlreadyPushed(_))
    ));
    cleanup(dir);
    cleanup(remote);
}

#[test]
fn un_revert_qui_bute_sur_un_conflit_ne_touche_a_rien() {
    let (remote, dir) = pushed_commit("revertconflit");
    let repo = Repo::discover(&dir).unwrap();
    let pushed = head(&dir);
    // Un commit local réécrit la même ligne : défaire le commit envoyé coince.
    commit_file(&dir, "b.txt", "travail retouché ensuite", "Retouche de b");
    let before = head(&dir);

    let result = repo.revert_commits(&[pushed]);
    assert!(
        matches!(result, Err(GitError::Refused(_))),
        "refusé : {result:?}"
    );
    assert_eq!(head(&dir), before, "rien n'a bougé");
    assert_eq!(read(&dir, "b.txt"), "travail retouché ensuite");
    assert!(git(&dir, &["status", "--porcelain"]).is_empty());
    cleanup(dir);
    cleanup(remote);
}
