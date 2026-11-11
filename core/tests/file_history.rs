//! V2 — L'historique d'un seul fichier : ses versions, ce que chacune a changé,
//! et revenir à l'une d'elles sans toucher au reste.

mod common;

use common::*;
use rewind_core::{DiffLineKind, Repo};

/// panier.js passe par trois versions, puis est renommé.
fn repo_with_file_history(label: &str) -> std::path::PathBuf {
    let dir = repo_with_commit(label);
    commit_file(
        &dir,
        "panier.js",
        "total = prix\n",
        "Première version du panier",
    );
    commit_file(&dir, "autre.txt", "x", "Un autre fichier");
    commit_file(&dir, "panier.js", "total = prix * quantite\n", "Quantité");
    commit_file(
        &dir,
        "panier.js",
        "// Panier\ntotal = prix * quantite\n",
        "Commentaire",
    );
    git(&dir, &["mv", "panier.js", "caddie.js"]);
    git(&dir, &["commit", "-q", "-m", "Renommage en caddie"]);
    dir
}

#[test]
fn les_versions_d_un_fichier_meme_renomme() {
    let dir = repo_with_file_history("historiquefichier");
    let repo = Repo::discover(&dir).unwrap();

    let versions = repo.file_history("caddie.js", 50).unwrap();
    let subjects: Vec<&str> = versions.iter().map(|v| v.subject.as_str()).collect();
    assert_eq!(
        subjects,
        [
            "Première version du panier",
            "Quantité",
            "Commentaire",
            "Renommage en caddie"
        ],
        "du plus ancien au plus récent, sans les commits qui ne le touchent pas"
    );
    assert_eq!(versions[0].number, 1);
    assert_eq!(
        versions[0].path, "panier.js",
        "le nom qu'il avait à l'époque"
    );
    assert_eq!(versions[3].path, "caddie.js");

    assert_eq!(
        repo.file_content(&versions[1]).unwrap(),
        "total = prix * quantite\n"
    );
    cleanup(dir);
}

#[test]
fn ce_qu_une_version_a_change() {
    let dir = repo_with_file_history("difffichier");
    let repo = Repo::discover(&dir).unwrap();
    let versions = repo.file_history("caddie.js", 50).unwrap();

    let diff = repo.file_diff(&versions[1]).unwrap();
    let removed: Vec<&str> = diff
        .iter()
        .filter(|l| l.kind == DiffLineKind::Removed)
        .map(|l| l.text.as_str())
        .collect();
    let added: Vec<&str> = diff
        .iter()
        .filter(|l| l.kind == DiffLineKind::Added)
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(removed, ["total = prix"]);
    assert_eq!(added, ["total = prix * quantite"]);
    cleanup(dir);
}

#[test]
fn revenir_a_une_version_sans_toucher_au_reste() {
    let dir = repo_with_file_history("restaurerversion");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "autre.txt", "travail en cours sur un autre fichier");
    let versions = repo.file_history("caddie.js", 50).unwrap();

    let description = repo
        .restore_file_version("caddie.js", &versions[0])
        .unwrap();
    assert!(
        description.starts_with("Remettre caddie.js à la version 1"),
        "reçu : {description}"
    );
    assert_eq!(
        read(&dir, "caddie.js"),
        "total = prix\n",
        "contenu de la version 1"
    );
    assert_eq!(
        read(&dir, "autre.txt"),
        "travail en cours sur un autre fichier",
        "les autres fichiers ne bougent pas"
    );

    repo.undo_last().unwrap();
    assert_eq!(
        read(&dir, "caddie.js"),
        "// Panier\ntotal = prix * quantite\n"
    );
    cleanup(dir);
}

#[test]
fn comparer_deux_versions_quelconques() {
    let dir = repo_with_file_history("comparerversions");
    let repo = Repo::discover(&dir).unwrap();
    let versions = repo.file_history("caddie.js", 50).unwrap();

    // De la version 1 (panier.js) à la version 4 (caddie.js, renommé) : tout le chemin.
    let diff = repo.file_diff_between(&versions[0], &versions[3]).unwrap();
    let lines = |kind: DiffLineKind| -> Vec<String> {
        diff.iter()
            .filter(|l| l.kind == kind)
            .map(|l| l.text.clone())
            .collect()
    };
    assert_eq!(lines(DiffLineKind::Removed), ["total = prix"]);
    assert_eq!(
        lines(DiffLineKind::Added),
        ["// Panier", "total = prix * quantite"]
    );
    cleanup(dir);
}

#[test]
fn un_fichier_jamais_commite_n_a_pas_d_historique() {
    let dir = repo_with_commit("sanshistorique");
    write(&dir, "nouveau.txt", "x");
    let repo = Repo::discover(&dir).unwrap();
    assert!(repo.file_history("nouveau.txt", 50).unwrap().is_empty());
    cleanup(dir);
}

#[test]
fn la_liste_des_fichiers_suivis_par_git() {
    let dir = repo_with_file_history("fichierssuivis");
    write(&dir, "brouillon.txt", "jamais ajouté");
    let repo = Repo::discover(&dir).unwrap();

    let files = repo.tracked_files().unwrap();
    assert!(files.contains(&"caddie.js".to_string()));
    assert!(files.contains(&"autre.txt".to_string()));
    assert!(!files.contains(&"panier.js".to_string()), "ancien nom");
    assert!(!files.contains(&"brouillon.txt".to_string()), "non suivi");
}
