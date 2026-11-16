//! Scénarios d'annulation : les critères de réussite de la V1 (voir SCOPE.fr.md).

mod common;

use std::fs;

use common::*;
use rewind_core::{Change, Repo};

/// Critère 1 : commit puis annulation → retour exact à l'état précédent.
#[test]
fn annuler_un_commit() {
    let dir = repo_with_commit("annulercommit");
    let initial = head(&dir);
    let repo = Repo::discover(&dir).unwrap();

    write(&dir, "b.txt", "nouveau");
    repo.stage(&entry(&repo, "b.txt")).unwrap();
    let before = repo.status().unwrap();

    repo.commit("Ajout de b").unwrap();
    assert_ne!(head(&dir), initial, "le commit a bien été créé");

    let description = repo.undo_last().unwrap();
    assert_eq!(description, "Annuler : Commit « Ajout de b »");
    assert_eq!(
        head(&dir),
        initial,
        "la branche est revenue au commit initial"
    );
    assert_eq!(
        repo.status().unwrap(),
        before,
        "b.txt est de nouveau prêt à commit"
    );
    assert_eq!(read(&dir, "b.txt"), "nouveau");
    cleanup(dir);
}

#[test]
fn annuler_un_ajout_a_l_index() {
    let dir = repo_with_commit("annulerindex");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "a.txt", "v2");

    repo.stage(&entry(&repo, "a.txt")).unwrap();
    assert_eq!(entry(&repo, "a.txt").index, Some(Change::Modified));

    repo.undo_last().unwrap();
    let a = entry(&repo, "a.txt");
    assert_eq!(a.index, None, "a.txt n'est plus indexé");
    assert_eq!(
        a.worktree,
        Some(Change::Modified),
        "mais la modification est gardée"
    );
    assert_eq!(read(&dir, "a.txt"), "v2");
    cleanup(dir);
}

#[test]
fn annuler_deux_fois_retablit() {
    let dir = repo_with_commit("retablir");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "a.txt", "v2");
    repo.stage(&entry(&repo, "a.txt")).unwrap();
    let staged = repo.status().unwrap();

    repo.undo_last().unwrap();
    assert_ne!(repo.status().unwrap(), staged);

    repo.undo_last().unwrap();
    assert_eq!(
        repo.status().unwrap(),
        staged,
        "la deuxième annulation rétablit"
    );
    cleanup(dir);
}

/// Critère 2 : des modifications non commitées effacées par erreur → récupérées.
#[test]
fn recuperer_un_travail_efface() {
    let dir = repo_with_commit("recuperer");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "a.txt", "v2 non commitée");
    write(&dir, "notes.txt", "fichier jamais commité");
    write(&dir, "b.txt", "indexé");
    git(&dir, &["add", "b.txt"]);
    let before = repo.status().unwrap();

    let snapshot = repo.snapshot("test").unwrap();
    assert_eq!(
        repo.status().unwrap(),
        before,
        "le snapshot ne touche à rien"
    );

    // La catastrophe, faite hors de rewind.
    git(&dir, &["reset", "-q", "--hard"]);
    fs::remove_file(dir.join("notes.txt")).unwrap();
    assert_eq!(read(&dir, "a.txt"), "v1");

    repo.restore(&repo.load_snapshot(&snapshot.reference).unwrap())
        .unwrap();
    assert_eq!(read(&dir, "a.txt"), "v2 non commitée");
    assert_eq!(read(&dir, "notes.txt"), "fichier jamais commité");
    assert_eq!(
        repo.status().unwrap(),
        before,
        "index et fichiers sont revenus"
    );
    cleanup(dir);
}

#[test]
fn le_premier_commit_est_annulable() {
    let dir = new_repo("premiercommit");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "a.txt", "v1");
    repo.stage_all().unwrap();
    repo.commit("Premier commit").unwrap();
    assert!(repo.status().unwrap().branch.oid.is_some());

    repo.undo_last().unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.branch.oid, None, "plus aucun commit");
    assert_eq!(status.branch.head, "main");
    assert_eq!(entry(&repo, "a.txt").index, Some(Change::Added));
    cleanup(dir);
}

#[test]
fn retirer_un_fichier_du_commit() {
    let dir = repo_with_commit("retirer");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "a.txt", "v2");
    git(&dir, &["add", "a.txt"]);

    repo.unstage(&entry(&repo, "a.txt")).unwrap();
    let a = entry(&repo, "a.txt");
    assert_eq!((a.index, a.worktree), (None, Some(Change::Modified)));
    cleanup(dir);
}

/// Chronologie : revenir plusieurs actions en arrière d'un coup, puis rétablir.
#[test]
fn revenir_a_un_point_de_la_chronologie() {
    let dir = repo_with_commit("chronologie");
    let initial = head(&dir);
    let repo = Repo::discover(&dir).unwrap();

    write(&dir, "a.txt", "v2");
    repo.stage(&entry(&repo, "a.txt")).unwrap(); // action 0
    let before_first_commit = repo.status().unwrap();
    repo.commit("Commit 1").unwrap(); // action 1
    write(&dir, "c.txt", "créé plus tard");
    repo.stage_all().unwrap(); // action 2
    repo.commit("Commit 2").unwrap(); // action 3
    let latest = head(&dir);
    let latest_status = repo.status().unwrap();

    let journal = repo.journal().unwrap();
    assert_eq!(journal.len(), 4);

    // Aperçu avant de revenir juste avant « Commit 1 ».
    let target = repo.load_snapshot(&journal[1].snapshot).unwrap();
    let preview = repo.preview_restore(&target).unwrap();
    assert!(preview.commit.is_some(), "le commit va changer");
    assert!(preview.branch.is_none(), "la branche reste main");
    assert!(preview.changes.contains(&(Change::Deleted, "c.txt".into())));
    assert_eq!(
        read(&dir, "c.txt"),
        "créé plus tard",
        "l'aperçu ne touche à rien"
    );

    let description = repo.rewind_to(&journal[1]).unwrap();
    assert_eq!(description, "Revenir avant : Commit « Commit 1 »");
    assert_eq!(head(&dir), initial);
    assert_eq!(repo.status().unwrap(), before_first_commit);
    assert!(!dir.join("c.txt").exists(), "c.txt n'existait pas encore");

    // Le retour en arrière est lui-même annulable.
    repo.undo_last().unwrap();
    assert_eq!(head(&dir), latest);
    assert_eq!(repo.status().unwrap(), latest_status);
    assert_eq!(read(&dir, "c.txt"), "créé plus tard");
    cleanup(dir);
}

#[test]
fn l_apercu_signale_un_changement_d_index() {
    let dir = repo_with_commit("apercuindex");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "a.txt", "v2");
    repo.stage(&entry(&repo, "a.txt")).unwrap();

    let last = repo.last_action().unwrap().unwrap();
    let preview = repo
        .preview_restore(&repo.load_snapshot(&last.snapshot).unwrap())
        .unwrap();
    assert!(preview.changes.is_empty(), "les fichiers ne changent pas");
    assert_eq!(preview.staging, ["a.txt"]);
    assert!(!preview.is_empty());
    cleanup(dir);
}

#[test]
fn rien_a_annuler() {
    let dir = repo_with_commit("rien");
    let repo = Repo::discover(&dir).unwrap();
    let error = repo.undo_last().unwrap_err();
    assert_eq!(error.to_string(), "Rien à annuler pour l'instant.");
    cleanup(dir);
}

#[test]
fn une_action_ratee_n_est_pas_journalisee() {
    let dir = repo_with_commit("ratee");
    let repo = Repo::discover(&dir).unwrap();
    // Rien n'est indexé : le commit doit échouer.
    assert!(repo.commit("Commit vide").is_err());
    assert!(repo.journal().unwrap().is_empty());
    let snapshots = git(&dir, &["for-each-ref", "refs/rewind/"]);
    assert!(snapshots.is_empty(), "le snapshot inutile a été supprimé");
    cleanup(dir);
}
