//! V2 — Résoudre les conflits d'une fusion, fichier par fichier.

mod common;

use std::path::PathBuf;

use common::*;
use rewind_core::{Repo, Side};

/// main et f1 modifient tous les deux a.txt et b.txt : deux conflits.
fn conflicting_branches(label: &str) -> (PathBuf, String) {
    let dir = repo_with_commit(label);
    commit_file(&dir, "b.txt", "b d'origine\n", "Ajout de b");
    git(&dir, &["switch", "-q", "-c", "f1"]);
    write(&dir, "a.txt", "a de f1\n");
    write(&dir, "b.txt", "b de f1\n");
    git(&dir, &["commit", "-q", "-am", "Changements de f1"]);
    git(&dir, &["switch", "-q", "main"]);
    write(&dir, "a.txt", "a de main\n");
    write(&dir, "b.txt", "b de main\n");
    git(&dir, &["commit", "-q", "-am", "Changements de main"]);
    let before = head(&dir);
    (dir, before)
}

#[test]
fn resoudre_en_choisissant_un_cote_par_fichier() {
    let (dir, _) = conflicting_branches("conflitscotes");
    let repo = Repo::discover(&dir).unwrap();

    repo.merge_with_conflicts("f1").unwrap();
    let state = repo.merge_state().unwrap().expect("une fusion en cours");
    assert_eq!(state.source, "f1");
    assert_eq!(state.conflicts.len(), 2);

    // L'explication : pour chaque conflit, ma version et la leur.
    let a = state.conflicts.iter().find(|c| c.path == "a.txt").unwrap();
    assert_eq!(a.hunks.len(), 1);
    assert_eq!(a.hunks[0].ours, ["a de main"]);
    assert_eq!(a.hunks[0].theirs, ["a de f1"]);

    repo.resolve_conflict("a.txt", Side::Ours).unwrap();
    repo.resolve_conflict("b.txt", Side::Theirs).unwrap();
    assert!(repo.merge_state().unwrap().unwrap().conflicts.is_empty());

    let description = repo.merge_continue().unwrap();
    assert_eq!(description, "Terminer la fusion de f1 dans main");
    assert_eq!(read(&dir, "a.txt"), "a de main\n");
    assert_eq!(read(&dir, "b.txt"), "b de f1\n");
    assert!(
        repo.merge_state().unwrap().is_none(),
        "la fusion est terminée"
    );
    let parents = git(&dir, &["rev-list", "--parents", "-n1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "un vrai commit de fusion"
    );
    cleanup(dir);
}

#[test]
fn corriger_soi_meme_dans_son_editeur() {
    let (dir, _) = conflicting_branches("conflitsediteur");
    let repo = Repo::discover(&dir).unwrap();
    repo.merge_with_conflicts("f1").unwrap();

    // Marqueurs encore présents : refusé.
    let error = repo.mark_resolved("a.txt").unwrap_err().to_string();
    assert!(error.contains("<<<<<<<"), "reçu : {error}");

    write(&dir, "a.txt", "un mélange des deux\n");
    repo.mark_resolved("a.txt").unwrap();
    let state = repo.merge_state().unwrap().unwrap();
    assert_eq!(state.conflicts.len(), 1, "il reste b.txt");
    assert_eq!(state.resolved, ["a.txt"]);
    cleanup(dir);
}

#[test]
fn terminer_refuse_tant_qu_il_reste_des_conflits() {
    let (dir, _) = conflicting_branches("conflitsreste");
    let repo = Repo::discover(&dir).unwrap();
    repo.merge_with_conflicts("f1").unwrap();
    repo.resolve_conflict("a.txt", Side::Ours).unwrap();

    let error = repo.merge_continue().unwrap_err().to_string();
    assert!(error.contains("b.txt"), "reçu : {error}");
    cleanup(dir);
}

#[test]
fn abandonner_revient_exactement_avant() {
    let (dir, before) = conflicting_branches("conflitsabandon");
    let repo = Repo::discover(&dir).unwrap();
    repo.merge_with_conflicts("f1").unwrap();
    repo.resolve_conflict("a.txt", Side::Theirs).unwrap();

    repo.merge_abort().unwrap();
    assert!(repo.merge_state().unwrap().is_none());
    assert_eq!(head(&dir), before);
    assert_eq!(read(&dir, "a.txt"), "a de main\n");
    assert!(repo.status().unwrap().is_clean());
    cleanup(dir);
}

#[test]
fn une_fusion_terminee_s_annule_d_un_coup() {
    let (dir, before) = conflicting_branches("conflitsannuler");
    let repo = Repo::discover(&dir).unwrap();
    repo.merge_with_conflicts("f1").unwrap();
    repo.resolve_conflict("a.txt", Side::Theirs).unwrap();
    repo.resolve_conflict("b.txt", Side::Theirs).unwrap();
    repo.merge_continue().unwrap();

    repo.undo_last().unwrap();
    assert_eq!(head(&dir), before, "u défait toute la fusion");
    assert_eq!(read(&dir, "a.txt"), "a de main\n");
    cleanup(dir);
}

#[test]
fn pendant_la_fusion_les_autres_actions_sont_bloquees() {
    let (dir, _) = conflicting_branches("conflitsbloque");
    let repo = Repo::discover(&dir).unwrap();
    repo.merge_with_conflicts("f1").unwrap();
    let error = repo.create_branch("autre", "main").unwrap_err().to_string();
    assert!(error.contains("merge"), "reçu : {error}");
    cleanup(dir);
}
