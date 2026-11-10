//! V2 — Fusionner une branche, avec un aperçu calculé sans rien toucher.

mod common;

use common::*;
use rewind_core::{Change, MergeKind, Repo};

/// main et f1 ont chacun avancé, sur des fichiers différents.
fn diverged_branches(label: &str) -> std::path::PathBuf {
    let dir = repo_with_commit(label);
    git(&dir, &["switch", "-q", "-c", "f1"]);
    commit_file(&dir, "f1.txt", "travail de f1", "Ajout de f1");
    git(&dir, &["switch", "-q", "main"]);
    commit_file(&dir, "main.txt", "travail de main", "Ajout de main");
    dir
}

#[test]
fn apercu_puis_fusion_annulable() {
    let dir = diverged_branches("mergesimple");
    let repo = Repo::discover(&dir).unwrap();
    let before = head(&dir);

    let preview = repo.merge_preview("f1").unwrap();
    assert_eq!(preview.kind, MergeKind::Merge);
    assert_eq!(preview.commits, ["Ajout de f1"]);
    assert_eq!(preview.changes, [(Change::Added, "f1.txt".to_string())]);
    assert!(preview.conflicts.is_empty());
    assert!(!dir.join("f1.txt").exists(), "l'aperçu ne touche à rien");

    let description = repo.merge("f1").unwrap();
    assert_eq!(description, "Fusionner f1 dans main");
    assert_eq!(read(&dir, "f1.txt"), "travail de f1");
    let parents = git(&dir, &["rev-list", "--parents", "-n1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "un commit de fusion à deux parents"
    );

    repo.undo_last().unwrap();
    assert_eq!(head(&dir), before, "u annule la fusion");
    assert!(!dir.join("f1.txt").exists());
    cleanup(dir);
}

#[test]
fn avance_rapide_quand_seule_la_branche_a_avance() {
    let dir = repo_with_commit("mergeff");
    git(&dir, &["switch", "-q", "-c", "f1"]);
    commit_file(&dir, "f1.txt", "x", "Ajout de f1");
    let f1 = head(&dir);
    git(&dir, &["switch", "-q", "main"]);
    let repo = Repo::discover(&dir).unwrap();

    assert_eq!(
        repo.merge_preview("f1").unwrap().kind,
        MergeKind::FastForward
    );
    repo.merge("f1").unwrap();
    assert_eq!(head(&dir), f1, "main avance simplement jusqu'à f1");
    cleanup(dir);
}

#[test]
fn rien_a_fusionner_quand_tout_est_deja_la() {
    let dir = repo_with_commit("mergeajour");
    git(&dir, &["branch", "ancienne"]);
    commit_file(&dir, "b.txt", "b", "Plus récent");
    let repo = Repo::discover(&dir).unwrap();

    assert_eq!(
        repo.merge_preview("ancienne").unwrap().kind,
        MergeKind::UpToDate
    );
    assert_eq!(
        repo.merge("ancienne").unwrap(),
        "main contient déjà tout le travail de ancienne"
    );
    assert!(repo.journal().unwrap().is_empty(), "rien à annuler");
    cleanup(dir);
}

#[test]
fn un_vrai_conflit_est_signale_et_rien_n_est_touche() {
    let dir = repo_with_commit("mergeconflit");
    git(&dir, &["switch", "-q", "-c", "f1"]);
    commit_file(&dir, "a.txt", "version de f1", "a.txt sur f1");
    git(&dir, &["switch", "-q", "main"]);
    commit_file(&dir, "a.txt", "version de main", "a.txt sur main");
    let before = head(&dir);
    let repo = Repo::discover(&dir).unwrap();

    let preview = repo.merge_preview("f1").unwrap();
    assert_eq!(preview.conflicts, ["a.txt"]);

    let error = repo.merge("f1").unwrap_err().to_string();
    assert!(error.contains("conflit"), "reçu : {error}");
    assert!(error.contains("a.txt"), "le fichier est nommé : {error}");
    assert_eq!(head(&dir), before);
    assert_eq!(read(&dir, "a.txt"), "version de main");
    assert!(
        !dir.join(".git/MERGE_HEAD").exists(),
        "aucune fusion à moitié faite"
    );
    cleanup(dir);
}

#[test]
fn un_faux_conflit_d_espaces_est_regle_automatiquement() {
    let dir = repo_with_commit("mergeespaces");
    commit_file(&dir, "code.txt", "if x {\n    go();\n}\n", "Code");
    git(&dir, &["switch", "-q", "-c", "f1"]);
    // f1 change vraiment la ligne du milieu…
    commit_file(
        &dir,
        "code.txt",
        "if x {\n    stop();\n}\n",
        "Correction sur f1",
    );
    git(&dir, &["switch", "-q", "main"]);
    // … main ne change que l'indentation de la même ligne.
    commit_file(
        &dir,
        "code.txt",
        "if x {\n        go();\n}\n",
        "Indentation sur main",
    );
    let repo = Repo::discover(&dir).unwrap();

    let preview = repo.merge_preview("f1").unwrap();
    assert!(
        preview.conflicts.is_empty(),
        "reçu : {:?}",
        preview.conflicts
    );
    assert!(preview.whitespace_resolved);

    repo.merge("f1").unwrap();
    assert!(
        read(&dir, "code.txt").contains("stop();"),
        "le vrai changement est gardé"
    );
    cleanup(dir);
}

#[test]
fn refuse_avec_du_travail_non_commite() {
    let dir = diverged_branches("mergesale");
    write(&dir, "a.txt", "en cours");
    let repo = Repo::discover(&dir).unwrap();
    let error = repo.merge("f1").unwrap_err().to_string();
    assert!(error.contains("commit"), "reçu : {error}");
    assert_eq!(read(&dir, "a.txt"), "en cours");
    cleanup(dir);
}
