//! V1.5 — Mémoire locale : chaque branche a son « ombre », qui sauvegarde
//! automatiquement le travail jamais commité. Ces tests sont les critères de
//! réussite de la V1.5 inscrits dans SCOPE.fr.md.

mod common;

use std::fs;

use common::*;
use rewind_core::Repo;

const DAY: u64 = 24 * 60 * 60;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[test]
fn une_sauvegarde_seulement_quand_quelque_chose_a_change() {
    let dir = repo_with_commit("ombrechangement");
    let repo = Repo::discover(&dir).unwrap();

    assert!(
        repo.autosave().unwrap().is_none(),
        "rien à sauvegarder : tout est commité"
    );
    write(&dir, "a.txt", "v2");
    assert!(repo.autosave().unwrap().is_some());
    assert!(repo.autosave().unwrap().is_none(), "rien n'a changé depuis");
    write(&dir, "a.txt", "v3");
    assert!(repo.autosave().unwrap().is_some());

    let saves = repo.shadow_saves("main", 50).unwrap();
    assert_eq!(saves.len(), 2, "deux sauvegardes, la plus récente d'abord");
    assert_eq!(repo.shadows().unwrap(), ["main"]);
    cleanup(dir);
}

/// Critère 1 : du travail jamais commité, écrasé par un `git reset --hard` tapé
/// hors de rewind, est récupéré depuis l'ombre.
#[test]
fn recuperer_du_travail_jamais_commite() {
    let dir = repo_with_commit("ombrereset");
    let repo = Repo::discover(&dir).unwrap();
    let before = head(&dir);
    write(&dir, "a.txt", "v2 jamais commitée");
    write(&dir, "notes.txt", "brouillon");
    repo.autosave().unwrap();

    git(&dir, &["reset", "-q", "--hard"]);
    fs::remove_file(dir.join("notes.txt")).unwrap();

    let save = &repo.shadow_saves("main", 50).unwrap()[0];
    let preview = repo.preview_shadow(save).unwrap();
    assert_eq!(preview.changes.len(), 2, "a.txt modifié, notes.txt recréé");

    let description = repo.restore_shadow(save).unwrap();
    assert!(
        description.starts_with("Restaurer la sauvegarde auto"),
        "reçu : {description}"
    );
    assert_eq!(read(&dir, "a.txt"), "v2 jamais commitée");
    assert_eq!(read(&dir, "notes.txt"), "brouillon");
    assert_eq!(head(&dir), before, "les commits ne bougent pas");

    repo.undo_last().unwrap();
    assert_eq!(read(&dir, "a.txt"), "v1", "et c'est annulable");
    cleanup(dir);
}

/// Critère 2 : un seul fichier restauré, sans toucher aux autres.
#[test]
fn restaurer_un_seul_fichier() {
    let dir = repo_with_commit("ombrefichier");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "a.txt", "a sauvegardé");
    write(&dir, "b.txt", "b sauvegardé");
    repo.autosave().unwrap();
    write(&dir, "a.txt", "a abîmé");
    write(&dir, "b.txt", "b plus récent, à garder");

    let save = &repo.shadow_saves("main", 50).unwrap()[0];
    repo.restore_file_from_save(save, "a.txt").unwrap();
    assert_eq!(read(&dir, "a.txt"), "a sauvegardé");
    assert_eq!(read(&dir, "b.txt"), "b plus récent, à garder");

    repo.undo_last().unwrap();
    assert_eq!(read(&dir, "a.txt"), "a abîmé");
    cleanup(dir);
}

/// Critère 3 : quand la branche reçoit un vrai commit, l'ombre s'y raccroche.
#[test]
fn l_ombre_suit_la_branche() {
    let dir = repo_with_commit("ombresuit");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "a.txt", "v2");
    repo.autosave().unwrap();
    git(&dir, &["commit", "-q", "-am", "Vrai commit"]);
    let real_commit = head(&dir);
    write(&dir, "a.txt", "v3");
    repo.autosave().unwrap();

    let saves = repo.shadow_saves("main", 50).unwrap();
    assert_eq!(saves.len(), 2, "l'historique de l'ombre continue");
    assert_eq!(
        saves[0].head, real_commit,
        "la sauvegarde connaît le nouveau commit"
    );
    let parents = git(&dir, &["rev-list", "--parents", "-n1", &saves[0].commit]);
    assert!(
        parents.contains(&real_commit),
        "l'ombre est raccrochée au vrai commit"
    );
    cleanup(dir);
}

/// Critère 4 : branche supprimée → ombre en corbeille, restaurable pendant 7 jours.
#[test]
fn la_corbeille_des_ombres() {
    let dir = repo_with_commit("ombrecorbeille");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.switch_branch("f1").unwrap();
    commit_file(&dir, "f1.txt", "commité", "Travail commité sur f1");
    let f1_tip = head(&dir);
    write(&dir, "f1.txt", "jamais commité");
    repo.autosave().unwrap();
    git(&dir, &["stash", "-q"]);
    git(&dir, &["switch", "-q", "main"]);
    git(&dir, &["branch", "-q", "-D", "f1"]);

    let today = now();
    repo.sweep_shadows(today).unwrap();
    assert!(
        repo.shadows().unwrap().is_empty(),
        "l'ombre a quitté les branches vivantes"
    );
    let trash = repo.trash().unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].branch, "f1");

    // Recréer la branche depuis la corbeille.
    repo.restore_branch_from_trash(&trash[0]).unwrap();
    assert_eq!(git(&dir, &["rev-parse", "f1"]), f1_tip);
    // Et son travail jamais commité est toujours là.
    repo.switch_branch("f1").unwrap();
    repo.restore_shadow(&trash[0].save).unwrap();
    assert_eq!(read(&dir, "f1.txt"), "jamais commité");

    // Au bout de 7 jours, la corbeille se vide… sauf ce qu'on a choisi de garder.
    repo.sweep_shadows(today + 8 * DAY).unwrap();
    assert!(repo.trash().unwrap().is_empty());
    cleanup(dir);
}

/// Une branche fusionnée (mais pas supprimée) : son travail est dans son parent,
/// son ombre part aussi à la corbeille, une seule fois.
#[test]
fn l_ombre_d_une_branche_fusionnee_part_a_la_corbeille() {
    let dir = repo_with_commit("ombrefusion");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.switch_branch("f1").unwrap();
    commit_file(&dir, "f1.txt", "début", "Début de f1");
    write(&dir, "f1.txt", "suite jamais commitée");
    repo.autosave().unwrap();
    git(&dir, &["commit", "-q", "-am", "Fin de f1"]);
    repo.switch_branch("main").unwrap();
    git(
        &dir,
        &["merge", "-q", "--no-ff", "-m", "Fusion de f1", "f1"],
    );

    let today = now();
    repo.sweep_shadows(today).unwrap();
    assert!(
        !repo.shadows().unwrap().contains(&"f1".to_string()),
        "l'ombre a quitté les branches vivantes"
    );
    let trash = repo.trash().unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].branch, "f1");
    assert!(
        git(&dir, &["branch", "--list", "f1"]).contains("f1"),
        "la branche elle-même n'est pas touchée"
    );

    // Un second rangement ne la met pas deux fois à la corbeille.
    repo.sweep_shadows(today + 60).unwrap();
    assert_eq!(repo.trash().unwrap().len(), 1);
    cleanup(dir);
}

/// La branche sur laquelle on travaille garde son ombre, même si elle est
/// fusionnée : on est peut-être en train de la continuer.
#[test]
fn la_branche_actuelle_garde_son_ombre_meme_fusionnee() {
    let dir = repo_with_commit("ombrefusionactuelle");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.switch_branch("f1").unwrap();
    commit_file(&dir, "f1.txt", "début", "Début de f1");
    repo.switch_branch("main").unwrap();
    git(
        &dir,
        &["merge", "-q", "--no-ff", "-m", "Fusion de f1", "f1"],
    );
    repo.switch_branch("f1").unwrap();
    write(&dir, "f1.txt", "on continue f1");
    repo.autosave().unwrap();

    repo.sweep_shadows(now()).unwrap();
    assert!(repo.shadows().unwrap().contains(&"f1".to_string()));
    assert!(repo.trash().unwrap().is_empty());
    cleanup(dir);
}

#[test]
fn garder_une_ombre_au_dela_de_7_jours() {
    let dir = repo_with_commit("ombregarder");
    let repo = Repo::discover(&dir).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.switch_branch("f1").unwrap();
    write(&dir, "x.txt", "précieux");
    repo.autosave().unwrap();
    fs::remove_file(dir.join("x.txt")).unwrap();
    git(&dir, &["switch", "-q", "main"]);
    git(&dir, &["branch", "-q", "-D", "f1"]);

    let today = now();
    repo.sweep_shadows(today).unwrap();
    repo.keep_shadow(&repo.trash().unwrap()[0]).unwrap();
    repo.sweep_shadows(today + 30 * DAY).unwrap();
    let trash = repo.trash().unwrap();
    assert_eq!(trash.len(), 1, "l'ombre gardée ne part pas");
    assert!(trash[0].kept);
    cleanup(dir);
}
