//! V2 — Assembler des versions de fonctionnalités qui n'ont jamais coexisté
//! (« F1 v2 + F2 v3 ») sur une branche d'essai, sans toucher aux branches d'origine.

mod common;

use common::*;
use rewind_core::{MergeKind, Repo};

/// f1 et f2 partent de main, avec trois versions chacune.
/// La version 3 de f1 est « cassée » ; on veut f1 v2 + f2 v3.
fn repo_with_two_features(label: &str, shared_conflict: bool) -> (std::path::PathBuf, Repo) {
    let dir = repo_with_commit(label);
    commit_file(&dir, "commun.txt", "origine\n", "Fichier commun");
    let repo = Repo::discover(&dir).unwrap();
    for name in ["f1", "f2"] {
        repo.create_branch(name, "main").unwrap();
        git(&dir, &["switch", "-q", name]);
        for v in 1..=3 {
            commit_file(
                &dir,
                &format!("{name}.txt"),
                &format!("{name} v{v}"),
                &format!("{name} version {v}"),
            );
            if shared_conflict && v == 2 {
                commit_file(
                    &dir,
                    "commun.txt",
                    &format!("modifié par {name}\n"),
                    "Commun",
                );
            }
        }
        git(&dir, &["switch", "-q", "main"]);
    }
    (dir, repo)
}

fn version(repo: &Repo, branch: &str, subject: &str) -> String {
    repo.branch_versions(branch, 50)
        .unwrap()
        .into_iter()
        .find(|v| v.subject == subject)
        .unwrap()
        .commit
}

#[test]
fn assembler_f1_v2_et_f2_v3_sur_une_branche_d_essai() {
    let (dir, repo) = repo_with_two_features("assemblage", false);
    let f1_tip = git(&dir, &["rev-parse", "f1"]);
    let f2_tip = git(&dir, &["rev-parse", "f2"]);
    let f1_v2 = version(&repo, "f1", "f1 version 2");
    let f2_v3 = version(&repo, "f2", "f2 version 3");

    let preview = repo
        .assembly_preview(&f1_v2, "f1 v2", &f2_v3, "f2 v3")
        .unwrap();
    assert_eq!(preview.kind, MergeKind::Merge);
    assert!(preview.conflicts.is_empty());
    assert!(!dir.join("f2.txt").exists(), "l'aperçu ne touche à rien");

    let description = repo
        .assemble("essai", "f1", &f1_v2, "f1 v2", &f2_v3, "f2 v3")
        .unwrap();
    assert_eq!(description, "Assembler f1 v2 + f2 v3 dans la branche essai");
    assert_eq!(repo.current_branch().as_deref(), Some("essai"));
    assert_eq!(read(&dir, "f1.txt"), "f1 v2", "la bonne version de f1");
    assert_eq!(read(&dir, "f2.txt"), "f2 v3", "la bonne version de f2");

    // Les branches d'origine ne sont jamais touchées.
    assert_eq!(git(&dir, &["rev-parse", "f1"]), f1_tip);
    assert_eq!(git(&dir, &["rev-parse", "f2"]), f2_tip);
    // La branche d'essai apparaît sous f1 dans l'arbre.
    let essai = repo
        .branches()
        .unwrap()
        .into_iter()
        .find(|b| b.name == "essai")
        .unwrap();
    assert_eq!(essai.parent.as_deref(), Some("f1"));

    // Annulable d'un coup : retour sur main, et plus de branche d'essai.
    repo.undo_last().unwrap();
    assert_eq!(repo.current_branch().as_deref(), Some("main"));
    assert!(!repo.branches().unwrap().iter().any(|b| b.name == "essai"));
    cleanup(dir);
}

#[test]
fn un_assemblage_en_conflit_ouvre_la_resolution() {
    let (dir, repo) = repo_with_two_features("assemblageconflit", true);
    let f1_v2 = version(&repo, "f1", "Commun");
    let f2_v3 = version(&repo, "f2", "f2 version 3");

    let preview = repo
        .assembly_preview(&f1_v2, "f1 v2", &f2_v3, "f2 v3")
        .unwrap();
    assert_eq!(preview.conflicts, ["commun.txt"]);

    repo.assemble("essai", "f1", &f1_v2, "f1 v2", &f2_v3, "f2 v3")
        .unwrap();
    let state = repo.merge_state().unwrap().expect("une résolution à faire");
    assert_eq!(state.source, "f2 v3");
    assert_eq!(state.target, "essai");
    cleanup(dir);
}

#[test]
fn refuse_un_nom_de_branche_d_essai_deja_pris() {
    let (dir, repo) = repo_with_two_features("assemblagenom", false);
    let f1_v2 = version(&repo, "f1", "f1 version 2");
    let f2_v3 = version(&repo, "f2", "f2 version 3");
    let error = repo
        .assemble("f2", "f1", &f1_v2, "f1 v2", &f2_v3, "f2 v3")
        .unwrap_err()
        .to_string();
    assert!(error.contains("existe déjà"), "reçu : {error}");
    cleanup(dir);
}
