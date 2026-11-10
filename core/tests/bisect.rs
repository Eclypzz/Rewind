//! V2 — Trouver le commit qui a cassé quelque chose (recherche par dichotomie).

mod common;

use std::path::PathBuf;

use common::*;
use rewind_core::{BisectStep, Repo};

/// Huit commits ; le cinquième introduit un bug qui reste ensuite.
/// Renvoie le dépôt et le hash du premier commit (qui marchait).
fn repo_with_bug(label: &str) -> (PathBuf, String) {
    let dir = repo_with_commit(label);
    commit_file(&dir, "calc.txt", "ok", "Commit 1");
    let good = head(&dir);
    for n in 2..=8 {
        // Seul le commit 5 touche calc.txt : il y introduit le bug.
        let (file, content) = if n == 5 {
            ("calc.txt", "bug".to_string())
        } else {
            ("journal.txt", format!("étape {n}"))
        };
        commit_file(&dir, file, &content, &format!("Commit {n}"));
        commit_file(&dir, &format!("f{n}.txt"), "x", &format!("Fichier {n}"));
    }
    (dir, good)
}

#[test]
fn trouver_le_commit_fautif_en_repondant_oui_ou_non() {
    let (dir, good) = repo_with_bug("bisectmanuel");
    let repo = Repo::discover(&dir).unwrap();
    let before = head(&dir);

    let mut step = repo.bisect_start(&good).unwrap();
    let mut tests = 0;
    let culprit = loop {
        match step {
            BisectStep::Testing { .. } => {
                tests += 1;
                // « Ça marche ? » : on regarde le fichier, comme le ferait un humain.
                let works = read(&dir, "calc.txt") == "ok";
                step = repo.bisect_mark(works).unwrap();
            }
            BisectStep::Found(culprit) => break culprit,
        }
    };

    assert_eq!(culprit.subject, "Commit 5");
    assert!(culprit.files.iter().any(|(_, path)| path == "calc.txt"));
    assert!(tests <= 4, "14 commits : 4 essais au plus, pas {tests}");
    assert_eq!(head(&dir), before, "retour au point de départ");
    assert_eq!(repo.current_branch().as_deref(), Some("main"));
    assert!(
        repo.bisect_session().unwrap().is_none(),
        "la recherche est terminée"
    );
    cleanup(dir);
}

#[test]
fn trouver_le_commit_fautif_automatiquement() {
    let (dir, good) = repo_with_bug("bisectauto");
    let repo = Repo::discover(&dir).unwrap();
    repo.bisect_start(&good).unwrap();

    // « Ça marche » = calc.txt est identique à la version qui marchait.
    let command = format!("git diff --quiet {good} -- calc.txt");
    let BisectStep::Found(culprit) = repo.bisect_run(&command).unwrap() else {
        panic!("la recherche automatique doit aboutir");
    };
    assert_eq!(culprit.subject, "Commit 5");
    assert_eq!(repo.current_branch().as_deref(), Some("main"));
    cleanup(dir);
}

#[test]
fn chaque_etape_dit_ou_on_en_est() {
    let (dir, good) = repo_with_bug("bisectetapes");
    let repo = Repo::discover(&dir).unwrap();
    let BisectStep::Testing {
        commit,
        remaining,
        steps_left,
    } = repo.bisect_start(&good).unwrap()
    else {
        panic!("une première version à tester");
    };
    assert_eq!(remaining, 14, "14 commits candidats");
    assert_eq!(steps_left, 4, "environ 4 essais");
    assert_eq!(
        head(&dir),
        commit.commit,
        "le dossier montre la version à tester"
    );
    assert_eq!(
        repo.current_branch(),
        None,
        "HEAD détachée pendant la recherche"
    );

    // Pendant la recherche, les autres actions sont bloquées.
    let error = repo.stage_all().unwrap_err().to_string();
    assert!(error.contains("recherche"), "reçu : {error}");

    // Abandonner ramène à la branche, sans rien perdre.
    repo.bisect_abort().unwrap();
    assert_eq!(repo.current_branch().as_deref(), Some("main"));
    assert!(repo.bisect_session().unwrap().is_none());
    cleanup(dir);
}

#[test]
fn refuse_si_du_travail_n_est_pas_commite() {
    let (dir, good) = repo_with_bug("bisectsale");
    write(&dir, "calc.txt", "travail en cours");
    let repo = Repo::discover(&dir).unwrap();
    let error = repo.bisect_start(&good).unwrap_err().to_string();
    assert!(error.contains("commit"), "reçu : {error}");
    assert_eq!(read(&dir, "calc.txt"), "travail en cours", "rien n'a bougé");
    cleanup(dir);
}

#[test]
fn le_point_de_depart_doit_etre_plus_ancien() {
    let (dir, _) = repo_with_bug("bisectordre");
    let repo = Repo::discover(&dir).unwrap();
    git(&dir, &["switch", "-q", "-c", "ailleurs", "HEAD~3"]);
    commit_file(&dir, "autre.txt", "x", "Ailleurs");
    let elsewhere = head(&dir);
    git(&dir, &["switch", "-q", "main"]);

    let error = repo.bisect_start(&elsewhere).unwrap_err().to_string();
    assert!(error.contains("ancêtre"), "reçu : {error}");
    cleanup(dir);
}
