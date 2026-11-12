//! Le stockage hors du dépôt : les sauvegardes automatiques survivent à une
//! suppression du dossier ou à un reclonage.

mod common;

use common::*;
use rewind_core::Repo;

const NOW: u64 = 1_800_000_000;

#[test]
fn un_depot_reclone_retrouve_son_travail_non_commite() {
    let base = temp_dir("copies-reclone");
    let remote = remote_with_commit("reclone");

    // Premier clone : du travail jamais commité, sauvegardé (et copié hors du dépôt).
    let first = clone_of(&remote, "reclone-a");
    write(&first, "a.txt", "travail jamais commité");
    let repo = Repo::discover(&first).unwrap();
    assert!(repo.protect(NOW, Some(&base)).unwrap().is_some());
    assert!(
        repo.missing_backups(&base).unwrap().is_empty(),
        "le dépôt d'origine a déjà tout"
    );

    // Catastrophe : le dossier est supprimé, le projet recloné.
    cleanup(first);
    let second = clone_of(&remote, "reclone-b");
    let repo = Repo::discover(&second).unwrap();
    let missing = repo.missing_backups(&base).unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].branch, "main");

    // Import : la sauvegarde arrive dans la corbeille, gardée, et se restaure.
    let message = repo.import_backups(&base, NOW).unwrap();
    assert!(message.contains("1 sauvegarde"), "{message}");
    let trash = repo.trash().unwrap();
    assert_eq!(trash.len(), 1);
    assert!(
        trash[0].kept,
        "une sauvegarde retrouvée ne s'efface pas seule"
    );
    repo.restore_file_from_save(&trash[0].save, "a.txt")
        .unwrap();
    assert_eq!(read(&second, "a.txt"), "travail jamais commité");

    // Plus rien à importer ensuite.
    assert!(repo.missing_backups(&base).unwrap().is_empty());
    cleanup(second);
    cleanup(remote);
    cleanup(base);
}

#[test]
fn chaque_projet_a_sa_propre_copie() {
    let base = temp_dir("copies-projets");
    let remote = remote_with_commit("projets");
    let a = clone_of(&remote, "projets-a");
    let b = clone_of(&remote, "projets-b");
    let other = repo_with_commit("projets-autre");
    let dir = |path: &std::path::Path| Repo::discover(path).unwrap().backup_dir(&base);

    assert_eq!(
        dir(&a),
        dir(&b),
        "deux clones du même projet : la même copie"
    );
    assert_ne!(dir(&a), dir(&other), "un autre projet : une autre copie");
    assert!(dir(&a).starts_with(&base));
    for path in [a, b, other, remote, base] {
        cleanup(path);
    }
}

#[test]
fn sans_travail_nouveau_rien_n_est_copie() {
    let base = temp_dir("copies-rien");
    let dir = repo_with_commit("copies-rien");
    let repo = Repo::discover(&dir).unwrap();

    assert!(repo.protect(NOW, Some(&base)).unwrap().is_none());
    assert!(
        !repo.backup_dir(&base).exists(),
        "pas de copie créée tant qu'il n'y a rien à protéger"
    );
    cleanup(dir);
    cleanup(base);
}
