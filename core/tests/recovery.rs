//! Récupération : retrouver ce qu'une commande tapée HORS de rewind a fait perdre.
//! On s'appuie sur le reflog, le journal que Git tient de chaque déplacement de HEAD.

mod common;

use common::*;
use rewind_core::Repo;

/// La catastrophe classique : deux commits effacés par un `reset --hard` tapé ailleurs.
fn repo_with_lost_commits(label: &str) -> (std::path::PathBuf, String) {
    let dir = repo_with_commit(label);
    commit_file(&dir, "b.txt", "b", "Ajout du formulaire");
    commit_file(&dir, "c.txt", "c", "Validation du formulaire");
    let lost = head(&dir);
    git(&dir, &["reset", "-q", "--hard", "HEAD~2"]);
    (dir, lost)
}

#[test]
fn l_historique_git_montre_les_commandes_tapees_ailleurs() {
    let (dir, lost) = repo_with_lost_commits("historique");
    let repo = Repo::discover(&dir).unwrap();

    let history = repo.git_history(50).unwrap();
    let descriptions: Vec<&str> = history.iter().map(|e| e.description.as_str()).collect();
    assert_eq!(
        descriptions,
        [
            "Reset vers HEAD~2",
            "Commit « Validation du formulaire »",
            "Commit « Ajout du formulaire »",
            "Premier commit « init »",
        ],
        "du plus récent au plus ancien, en français"
    );

    let validation = &history[1];
    assert_eq!(validation.commit, lost);
    assert!(validation.lost, "plus aucune branche ne contient ce commit");
    assert!(!history[3].lost, "le premier commit est toujours sur main");
    cleanup(dir);
}

#[test]
fn retrouver_un_commit_perdu_dans_une_nouvelle_branche() {
    let (dir, lost) = repo_with_lost_commits("recupbranche");
    let repo = Repo::discover(&dir).unwrap();
    let before = head(&dir);

    repo.create_branch("recuperation", &lost).unwrap();
    assert_eq!(git(&dir, &["rev-parse", "recuperation"]), lost);
    assert_eq!(head(&dir), before, "rien d'autre n'a bougé");
    assert!(
        !repo.git_history(50).unwrap()[1].lost,
        "le commit n'est plus perdu"
    );
    cleanup(dir);
}

#[test]
fn ramener_la_branche_sur_un_commit_perdu_est_annulable() {
    let (dir, lost) = repo_with_lost_commits("ramener");
    let repo = Repo::discover(&dir).unwrap();
    let before = head(&dir);
    write(&dir, "notes.txt", "jamais commité");

    let preview = repo.preview_reset(&lost).unwrap();
    assert!(preview.commit.is_some(), "le commit de main va changer");
    assert_eq!(preview.changes.len(), 2, "b.txt et c.txt vont revenir");

    let description = repo.reset_to_commit(&lost).unwrap();
    assert!(
        description.starts_with("Ramener main sur "),
        "reçu : {description}"
    );
    assert_eq!(head(&dir), lost);
    assert_eq!(read(&dir, "c.txt"), "c");
    assert_eq!(
        read(&dir, "notes.txt"),
        "jamais commité",
        "les fichiers non suivis ne sont pas touchés"
    );
    let status = repo.status().unwrap();
    assert_eq!(status.staged().count() + status.unstaged().count(), 0);

    repo.undo_last().unwrap();
    assert_eq!(head(&dir), before);
    assert!(!dir.join("c.txt").exists());
    cleanup(dir);
}

#[test]
fn les_retours_en_arriere_de_rewind_sont_reconnaissables() {
    let dir = repo_with_commit("reflogrewind");
    let repo = Repo::discover(&dir).unwrap();
    write(&dir, "b.txt", "b");
    repo.stage_all().unwrap();
    repo.commit("Ajout de b").unwrap();
    repo.undo_last().unwrap();

    let latest = &repo.git_history(50).unwrap()[0];
    assert!(
        latest.description.starts_with("rewind :"),
        "reçu : {}",
        latest.description
    );
    cleanup(dir);
}
