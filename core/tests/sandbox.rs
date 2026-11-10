//! Le bac à sable : un faux projet pour tout essayer sans risque.

mod common;

use common::*;
use rewind_core::{create_sandbox, BisectStep, MergeKind, Repo, SANDBOX_TEST_COMMAND};

#[test]
fn le_bac_a_sable_contient_toutes_les_situations_a_essayer() {
    let parent = temp_dir("bacasable");
    let dir = create_sandbox(&parent).unwrap();
    let repo = Repo::discover(&dir).unwrap();

    // Du travail en cours, pour voir le HUD.
    let status = repo.status().unwrap();
    assert!(status.unstaged().count() >= 1, "un fichier modifié");
    assert!(status.untracked().count() >= 1, "un fichier non suivi");
    assert_eq!(repo.current_branch().as_deref(), Some("main"));

    // Une carte du projet avec des sous-branches.
    let tree: Vec<(usize, String)> = repo
        .branch_tree()
        .unwrap()
        .into_iter()
        .map(|n| (n.depth, n.branch.name))
        .collect();
    assert!(tree.contains(&(1, "connexion".to_string())));
    assert!(tree.contains(&(2, "connexion-google".to_string())));

    // Une fusion propre et une fusion en conflit.
    let clean = repo.merge_preview("connexion").unwrap();
    assert_eq!(clean.kind, MergeKind::Merge);
    assert!(clean.conflicts.is_empty());
    assert!(!repo.merge_preview("couleurs").unwrap().conflicts.is_empty());

    // Un commit perdu, à retrouver dans l'historique Git.
    assert!(repo.git_history(50).unwrap().iter().any(|e| e.lost));

    cleanup(parent);
}

/// Sert aussi de test de non-régression : sa commande contient des guillemets,
/// qui étaient abîmés sous Windows avant que `shell_command` utilise `raw_arg`.
#[test]
fn le_bac_a_sable_cache_un_commit_fautif() {
    let parent = temp_dir("bacasablebisect");
    let dir = create_sandbox(&parent).unwrap();
    let repo = Repo::discover(&dir).unwrap();

    // La recherche exige un dossier propre : on range le travail en cours.
    git(&dir, &["stash", "-q", "-u"]);
    // La dernière version qui marchait : celle où le calcul du panier a été écrit.
    let good = repo
        .previous_versions(100)
        .unwrap()
        .into_iter()
        .find(|v| v.subject == "Calcul du panier")
        .unwrap();
    repo.bisect_start(&good.commit).unwrap();
    let BisectStep::Found(culprit) = repo.bisect_run(SANDBOX_TEST_COMMAND).unwrap() else {
        panic!("la recherche automatique doit aboutir");
    };
    assert_eq!(culprit.subject, "Optimisation du calcul du panier");
    cleanup(parent);
}

#[test]
fn deux_bacs_a_sable_ne_se_marchent_pas_dessus() {
    let parent = temp_dir("bacasabledeux");
    let a = create_sandbox(&parent).unwrap();
    let b = create_sandbox(&parent).unwrap();
    assert_ne!(a, b);
    cleanup(parent);
}
