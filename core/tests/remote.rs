//! Échanges avec le dépôt distant : fetch, pull, push.
//! Deux clones du même distant jouent deux développeurs, Alice et Bob.

mod common;

use common::*;
use rewind_core::Repo;

#[test]
fn envoyer_ses_commits() {
    let remote = remote_with_commit("push");
    let alice = clone_of(&remote, "push-alice");
    commit_file(&alice, "b.txt", "nouveau", "Ajout de b");
    let repo = Repo::discover(&alice).unwrap();

    let preview = repo.push_preview().unwrap();
    assert_eq!(preview.target, "origin/main");
    assert!(!preview.sets_upstream);
    assert_eq!(preview.commits, ["Ajout de b"]);

    let description = repo.push().unwrap();
    assert_eq!(description, "Envoyer main sur origin/main");
    assert_eq!(git(&remote, &["rev-parse", "main"]), head(&alice));
    assert_eq!(repo.status().unwrap().branch.ahead, 0);
    for dir in [remote, alice] {
        cleanup(dir);
    }
}

#[test]
fn envoyer_une_nouvelle_branche_la_relie_au_distant() {
    let remote = remote_with_commit("pushbranche");
    let alice = clone_of(&remote, "pushbranche-alice");
    let repo = Repo::discover(&alice).unwrap();
    repo.create_branch("f1", "main").unwrap();
    repo.switch_branch("f1").unwrap();
    commit_file(&alice, "f1.txt", "f1", "Travail sur f1");

    let preview = repo.push_preview().unwrap();
    assert_eq!(preview.target, "origin/f1");
    assert!(
        preview.sets_upstream,
        "f1 n'existe pas encore sur le distant"
    );
    assert_eq!(preview.commits, ["Travail sur f1"]);

    repo.push().unwrap();
    assert_eq!(git(&remote, &["rev-parse", "f1"]), head(&alice));
    assert_eq!(
        repo.status().unwrap().branch.upstream.as_deref(),
        Some("origin/f1")
    );
    for dir in [remote, alice] {
        cleanup(dir);
    }
}

#[test]
fn recuperer_les_commits_d_un_collegue_est_annulable() {
    let remote = remote_with_commit("pull");
    let alice = clone_of(&remote, "pull-alice");
    let bob = clone_of(&remote, "pull-bob");
    commit_file(&bob, "bob.txt", "de bob", "Travail de Bob");
    git(&bob, &["push", "-q"]);

    let repo = Repo::discover(&alice).unwrap();
    let before = head(&alice);

    repo.fetch().unwrap();
    assert_eq!(
        repo.status().unwrap().branch.behind,
        1,
        "fetch voit le commit de Bob"
    );
    assert_eq!(head(&alice), before, "fetch ne touche pas à la branche");

    let description = repo.pull().unwrap();
    assert_eq!(description, "Récupérer origin/main dans main");
    assert_eq!(head(&alice), head(&bob));
    assert_eq!(read(&alice, "bob.txt"), "de bob");

    repo.undo_last().unwrap();
    assert_eq!(head(&alice), before, "u annule le pull");
    for dir in [remote, alice, bob] {
        cleanup(dir);
    }
}

#[test]
fn recuperer_fusionne_quand_les_deux_cotes_ont_avance() {
    let remote = remote_with_commit("diverge");
    let alice = clone_of(&remote, "diverge-alice");
    let bob = clone_of(&remote, "diverge-bob");
    commit_file(&bob, "bob.txt", "de bob", "Travail de Bob");
    git(&bob, &["push", "-q"]);
    commit_file(&alice, "alice.txt", "d'alice", "Travail d'Alice");
    let before = head(&alice);
    let repo = Repo::discover(&alice).unwrap();

    // Tant qu'Alice n'a pas récupéré le travail de Bob, l'envoi est refusé.
    repo.fetch().unwrap();
    let error = repo.push().unwrap_err().to_string();
    assert!(
        error.contains("récupère"),
        "message clair attendu, reçu : {error}"
    );

    // Le pull fusionne les deux travaux (fichiers différents : sans conflit).
    repo.pull().unwrap();
    assert_eq!(read(&alice, "bob.txt"), "de bob");
    assert_eq!(read(&alice, "alice.txt"), "d'alice");
    let parents = git(&alice, &["rev-list", "--parents", "-n1", "HEAD"]);
    assert_eq!(parents.split_whitespace().count(), 3, "un commit de fusion");

    // L'envoi passe maintenant, et le pull reste annulable.
    repo.push().unwrap();
    repo.undo_last().unwrap();
    assert_eq!(head(&alice), before);
    for dir in [remote, alice, bob] {
        cleanup(dir);
    }
}

#[test]
fn recuperer_avec_conflit_ouvre_la_resolution() {
    let remote = remote_with_commit("pullconflit");
    let alice = clone_of(&remote, "pullconflit-alice");
    let bob = clone_of(&remote, "pullconflit-bob");
    commit_file(&bob, "a.txt", "version de bob", "a.txt par Bob");
    git(&bob, &["push", "-q"]);
    commit_file(&alice, "a.txt", "version d'alice", "a.txt par Alice");
    let repo = Repo::discover(&alice).unwrap();

    repo.pull().unwrap();
    let state = repo.merge_state().unwrap().expect("une fusion à résoudre");
    assert_eq!(state.source, "origin/main");
    assert_eq!(state.conflicts[0].path, "a.txt");
    for dir in [remote, alice, bob] {
        cleanup(dir);
    }
}

#[test]
fn recuperer_quand_tout_est_a_jour() {
    let remote = remote_with_commit("ajour");
    let alice = clone_of(&remote, "ajour-alice");
    let repo = Repo::discover(&alice).unwrap();
    assert_eq!(repo.pull().unwrap(), "main est déjà à jour");
    assert!(repo.journal().unwrap().is_empty(), "rien à annuler");
    for dir in [remote, alice] {
        cleanup(dir);
    }
}

#[test]
fn sans_distant_le_message_est_clair() {
    let dir = repo_with_commit("sansdistant");
    let repo = Repo::discover(&dir).unwrap();
    let error = repo.push().unwrap_err().to_string();
    assert!(error.contains("Aucun dépôt distant"), "reçu : {error}");
    cleanup(dir);
}
