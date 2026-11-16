//! Les tests de l'état : de vrais dépôts temporaires, pilotés comme le ferait la fenêtre.

use super::*;

/// Un espace de travail sur un bac à sable neuf.
fn sandbox_workspace(name: &str) -> Workspace {
    let parent = std::env::temp_dir().join(format!("rewind-gui-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&parent).unwrap();
    let dir = create_sandbox(&parent).unwrap();
    Workspace::new(Repo::discover(&dir).unwrap())
}

#[test]
fn la_relecture_du_depot_ne_gele_pas_la_fenetre() {
    let mut ws = sandbox_workspace("relecture");
    // Premier `tick` : sauvegarde dans l'ombre et relecture sont dues.
    let start = Instant::now();
    ws.tick();
    let elapsed = start.elapsed();
    assert!(ws.is_loading(), "la relecture doit tourner en arrière-plan");
    assert!(
        elapsed < Duration::from_millis(200),
        "tick a bloqué la fenêtre {elapsed:?}"
    );
    ws.wait_until_idle();
    assert!(
        ws.last_save.is_some(),
        "la sauvegarde dans l'ombre a eu lieu"
    );
}

#[test]
fn choisir_une_branche_charge_ses_versions_en_arriere_plan() {
    let mut ws = sandbox_workspace("versions");
    ws.select_branch("connexion");
    // L'utilisateur change d'avis avant la fin : seule la dernière demande compte.
    ws.select_branch("couleurs");
    assert!(
        ws.versions.is_empty(),
        "pas les versions d'une autre branche"
    );
    ws.wait_until_idle();
    assert_eq!(ws.selected_branch.as_deref(), Some("couleurs"));
    let expected = ws.repo.branch_versions("couleurs", VERSIONS_LIMIT).unwrap();
    assert_eq!(ws.versions.len(), expected.len());
    assert!(!ws.versions.is_empty());
}

#[test]
fn un_clic_sur_une_action_ne_gele_pas_la_fenetre() {
    let mut ws = sandbox_workspace("clic");
    let file = ws.status.as_ref().unwrap().files[0].clone();
    let start = Instant::now();
    ws.toggle_file(&file, false);
    let elapsed = start.elapsed();
    assert!(ws.is_acting(), "l'action doit tourner en arrière-plan");
    assert!(
        elapsed < Duration::from_millis(200),
        "le clic a bloqué {elapsed:?}"
    );

    // Une deuxième action pendant la première est refusée, avec un message.
    ws.stage_all();
    assert!(ws.notice.as_ref().is_some_and(|n| !n.ok));

    ws.wait_until_idle();
    let files = &ws.status.as_ref().unwrap().files;
    let staged = files
        .iter()
        .any(|f| f.path == file.path && f.index.is_some());
    assert!(staged, "le fichier a été ajouté au commit");
    assert_eq!(
        ws.timeline.len(),
        1,
        "l'action est au journal, donc annulable"
    );
}

#[test]
fn le_message_de_commit_n_est_efface_qu_en_cas_de_reussite() {
    let mut ws = sandbox_workspace("commit");
    // Rien d'indexé : le commit échoue, le message doit rester.
    ws.commit_message = "Mon travail".to_string();
    ws.commit();
    ws.wait_until_idle();
    assert_eq!(ws.commit_message, "Mon travail");

    ws.stage_all();
    ws.wait_until_idle();
    ws.commit();
    ws.wait_until_idle();
    assert!(ws.notice.as_ref().is_some_and(|n| n.ok));
    assert!(ws.commit_message.is_empty());
}

/// Un dépôt où `main` et `f1` ont modifié la même ligne : les fusionner crée un conflit.
pub(crate) fn conflict_workspace(name: &str) -> Workspace {
    let dir = std::env::temp_dir().join(format!("rewind-gui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@exemple.fr"])
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    let write = |text: &str| std::fs::write(dir.join("menu.txt"), text).unwrap();
    git(&["init", "-q", "-b", "main"]);
    write("Menu du jour\n");
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "Menu"]);
    git(&["branch", "f1"]);
    write("Menu du jour : pizza\n");
    git(&["commit", "-q", "-am", "Pizza"]);
    git(&["switch", "-q", "f1"]);
    write("Menu du jour : salade\n");
    git(&["commit", "-q", "-am", "Salade"]);
    git(&["switch", "-q", "main"]);
    Workspace::new(Repo::discover(&dir).unwrap())
}

#[test]
fn une_fusion_en_conflit_se_resout_dans_l_application() {
    let mut ws = conflict_workspace("conflit");
    ws.merge("f1");
    ws.wait_until_idle();
    // La fusion s'est arrêtée sur le conflit : la page qui le résout s'ouvre seule.
    assert_eq!(ws.page, Page::Conflicts);
    let merge = ws.merge.clone().expect("fusion en cours");
    assert_eq!(merge.conflicts.len(), 1);
    assert_eq!(
        merge.conflicts[0].hunks[0].theirs,
        ["Menu du jour : salade"]
    );

    ws.resolve_conflict("menu.txt", Side::Theirs);
    ws.wait_until_idle();
    assert!(ws.merge.as_ref().unwrap().conflicts.is_empty());

    ws.merge_continue();
    ws.wait_until_idle();
    assert!(ws.merge.is_none(), "fusion terminée");
    assert_eq!(ws.page, Page::Files, "on quitte la page des conflits");
    let content = std::fs::read_to_string(ws.repo.root().join("menu.txt")).unwrap();
    // `trim_end` : Git peut écrire des fins de ligne Windows (`\r\n`).
    assert_eq!(content.trim_end(), "Menu du jour : salade");
}

#[test]
fn abandonner_la_fusion_remet_tout_comme_avant() {
    let mut ws = conflict_workspace("abandon");
    ws.merge("f1");
    ws.wait_until_idle();
    ws.merge_abort();
    ws.wait_until_idle();
    assert!(ws.merge.is_none());
    let content = std::fs::read_to_string(ws.repo.root().join("menu.txt")).unwrap();
    assert_eq!(content.trim_end(), "Menu du jour : pizza");
}

#[test]
fn voyager_dans_les_versions_d_un_fichier() {
    let mut ws = conflict_workspace("versions-fichier");
    assert!(ws.tracked.contains(&"menu.txt".to_string()));
    ws.open_file_history("menu.txt");
    ws.wait_until_idle();
    assert_eq!(ws.page, Page::FileHistory);
    let view = ws.file_view.clone().expect("versions lues");
    assert_eq!(view.versions.len(), 2);
    assert_eq!(view.selected, 1, "on commence sur la plus récente");
    let added: Vec<&str> = view
        .diff
        .iter()
        .filter(|l| l.kind == rewind_core::DiffLineKind::Added)
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(added, ["Menu du jour : pizza"]);

    // Recul d'une version, fichier entier.
    ws.show_file_version(0, None, true);
    ws.wait_until_idle();
    let view = ws.file_view.clone().unwrap();
    assert_eq!(view.content.trim_end(), "Menu du jour");

    // Revenir à cette version : seul le fichier change, et c'est annulable.
    ws.restore_file_version("menu.txt", &view.versions[0]);
    ws.wait_until_idle();
    let content = std::fs::read_to_string(ws.repo.root().join("menu.txt")).unwrap();
    assert_eq!(content.trim_end(), "Menu du jour");
    assert_eq!(ws.timeline.len(), 1);
}

#[test]
fn un_fichier_jamais_commite_n_a_pas_de_versions() {
    let mut ws = conflict_workspace("sans-versions");
    std::fs::write(ws.repo.root().join("nouveau.txt"), "x").unwrap();
    ws.open_file_history("nouveau.txt");
    ws.wait_until_idle();
    assert!(ws.file_view.is_none());
    assert!(ws
        .notice
        .as_ref()
        .is_some_and(|n| !n.ok && n.text.contains("jamais")));
}

/// Une recherche démarrée sur le bac à sable, prête à être pilotée.
pub(crate) fn sandbox_bisect(name: &str) -> Workspace {
    let mut ws = clean_sandbox(name);
    start_bisect(&mut ws);
    ws
}

/// Le bac à sable, travail en cours rangé : la recherche exige un dossier propre.
fn clean_sandbox(name: &str) -> Workspace {
    let ws = sandbox_workspace(name);
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(ws.repo.root())
        .args(["stash", "-q", "-u"])
        .status()
        .unwrap()
        .success();
    assert!(ok);
    ws
}

/// Démarre la recherche à partir de « Calcul du panier », la dernière version
/// du bac à sable où le panier était juste.
fn start_bisect(ws: &mut Workspace) {
    ws.go_to(Page::Bisect);
    ws.wait_until_idle();
    let good = ws
        .good_versions
        .iter()
        .find(|v| v.subject == "Calcul du panier")
        .expect("version proposée")
        .commit
        .clone();
    ws.bisect_start(&good);
    ws.wait_until_idle();
    assert!(matches!(ws.bisect, Some(BisectStep::Testing { .. })));
}

#[test]
fn le_mode_automatique_trouve_le_commit_fautif() {
    let mut ws = clean_sandbox("bisect-auto");
    start_bisect(&mut ws);
    ws.bisect_run();
    ws.wait_until_idle();
    let Some(BisectStep::Found(culprit)) = ws.bisect.clone() else {
        panic!("coupable attendu, obtenu {:?}", ws.bisect);
    };
    assert_eq!(culprit.subject, "Optimisation du calcul du panier");
    // La relecture suivante ne doit pas effacer le résultat.
    ws.refresh();
    assert!(matches!(ws.bisect, Some(BisectStep::Found(_))));

    // Ses fichiers s'ouvrent sur la version du coupable.
    ws.open_file_history_at("panier.js", Some(&culprit.commit));
    ws.wait_until_idle();
    let view = ws.file_view.clone().unwrap();
    assert_eq!(view.versions[view.selected].commit, culprit.commit);

    ws.close_bisect();
    assert!(ws.bisect.is_none());
}

#[test]
fn repondre_a_la_main_jusqu_au_coupable() {
    let mut ws = clean_sandbox("bisect-main");
    start_bisect(&mut ws);
    // Toujours « cassé » : le coupable est le premier commit après la bonne version.
    for _ in 0..10 {
        if !matches!(ws.bisect, Some(BisectStep::Testing { .. })) {
            break;
        }
        ws.bisect_mark(false);
        ws.wait_until_idle();
    }
    let Some(BisectStep::Found(culprit)) = ws.bisect.clone() else {
        panic!("coupable attendu");
    };
    assert_eq!(culprit.subject, "Liste des produits");
}

#[test]
fn abandonner_la_recherche_revient_au_depart() {
    let mut ws = clean_sandbox("bisect-abandon");
    let head = ws.repo.run(&["rev-parse", "HEAD"]).unwrap();
    start_bisect(&mut ws);
    ws.bisect_abort();
    ws.wait_until_idle();
    assert!(ws.bisect.is_none());
    assert_eq!(ws.repo.run(&["rev-parse", "HEAD"]).unwrap(), head);
    assert_eq!(ws.repo.current_branch().as_deref(), Some("main"));
}

#[test]
fn assembler_deux_versions_dans_une_branche_d_essai() {
    let mut ws = clean_sandbox("assemblage");
    ws.start_assembly("connexion");
    ws.wait_until_idle();
    assert_eq!(ws.page, Page::Assemble);
    // connexion v1 : le formulaire, sans la vérification du mot de passe (v2).
    let v1 = ws.assembly.versions[0]
        .iter()
        .position(|v| v.subject == "Formulaire de connexion")
        .unwrap();
    ws.assembly_choose_version(0, v1);
    ws.assembly_choose_branch(1, "couleurs");
    ws.wait_until_idle();
    let last = ws.assembly.versions[1].len() - 1;
    ws.assembly_choose_version(1, last);
    ws.wait_until_idle();
    assert!(ws.assembly.preview.is_some(), "aperçu calculé");
    assert!(ws
        .assembly
        .name
        .starts_with("essai-connexion-v1-couleurs-v"));

    let name = ws.assembly.name.clone();
    ws.assemble();
    ws.wait_until_idle();
    assert_eq!(ws.repo.current_branch(), Some(name.clone()));
    assert_eq!(ws.selected_branch, Some(name));
    let root = ws.repo.root().to_path_buf();
    assert!(root.join("connexion.html").exists(), "connexion v1 est là");
    assert!(!root.join("connexion.js").exists(), "mais pas sa v2");
    assert_eq!(
        ws.timeline.len(),
        1,
        "une seule action, annulable d'un coup"
    );
}

/// Le dépôt des conflits, plus une branche `f2` partie de l'ancien menu, qui
/// ajoute un dessert (aucun conflit avec `main`). On est sur `f2`.
pub(crate) fn rebase_workspace(name: &str) -> Workspace {
    let ws = conflict_workspace(name);
    let root = ws.repo.root().to_path_buf();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["-c", "user.name=Test", "-c", "user.email=test@exemple.fr"])
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["switch", "-q", "-c", "f2", "main~1"]);
    std::fs::write(root.join("dessert.txt"), "Tarte\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "Dessert"]);
    Workspace::new(Repo::discover(&root).unwrap())
}

#[test]
fn rebaser_la_branche_actuelle_apres_un_apercu() {
    let mut ws = rebase_workspace("rebase");
    ws.ask_rebase("main");
    let Some(Dialog::Rebase { preview }) = &ws.dialog else {
        panic!("aperçu attendu");
    };
    assert_eq!(preview.commits, ["Dessert"]);
    assert!(preview.likely_conflicts.is_empty());

    ws.dialog = None;
    ws.rebase("main");
    ws.wait_until_idle();
    assert!(ws.notice.as_ref().is_some_and(|n| n.ok));
    let root = ws.repo.root();
    let menu = std::fs::read_to_string(root.join("menu.txt")).unwrap();
    assert_eq!(
        menu.trim_end(),
        "Menu du jour : pizza",
        "parti du dernier main"
    );
    assert!(root.join("dessert.txt").exists());
    assert_eq!(ws.timeline.len(), 1, "annulable");
}

#[test]
fn un_rebase_qui_coincerait_ne_touche_a_rien() {
    let mut ws = conflict_workspace("rebase-conflit");
    // Une copie du chemin : la closure n'emprunte donc pas `ws`, qu'on modifie après.
    let root = ws.repo.root().to_path_buf();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
    };
    git(&["switch", "-q", "f1"]);
    let before = git(&["rev-parse", "HEAD"]).stdout;
    ws.rebase("main");
    ws.wait_until_idle();
    assert!(ws.notice.as_ref().is_some_and(|n| !n.ok), "refusé");
    assert_eq!(git(&["rev-parse", "HEAD"]).stdout, before);
    assert!(ws.merge.is_none());
}

/// Ouvre un onglet de la chronologie et attend son contenu.
fn open_tab(ws: &mut Workspace, tab: TimelineTab) {
    ws.go_to(Page::Timeline);
    ws.set_timeline_tab(tab);
    ws.wait_until_idle();
}

#[test]
fn retrouver_un_commit_perdu_dans_l_historique_git() {
    let mut ws = clean_sandbox("historique");
    open_tab(&mut ws, TimelineTab::Git);
    // Le bac à sable a effacé « Bannière de promotion » avec un reset --hard.
    let lost = ws
        .git_history
        .iter()
        .find(|e| e.lost)
        .cloned()
        .expect("commit perdu signalé");
    ws.ask_reset(lost.clone());
    assert!(matches!(ws.dialog, Some(Dialog::Reset { .. })));
    ws.dialog = None;

    ws.reset_to_commit(&lost.commit);
    ws.wait_until_idle();
    assert!(
        ws.repo.root().join("promo.html").exists(),
        "commit récupéré"
    );
    assert_eq!(ws.timeline.len(), 1, "annulable");
}

#[test]
fn reprendre_un_fichier_depuis_une_sauvegarde_auto() {
    let mut ws = sandbox_workspace("sauvegardes");
    // Premier `tick` : la sauvegarde dans l'ombre du travail en cours.
    ws.tick();
    ws.wait_until_idle();
    open_tab(&mut ws, TimelineTab::Saves);
    let save = ws.saves.first().cloned().expect("une sauvegarde");

    // Catastrophe : le travail en cours sur index.html est écrasé.
    let root = ws.repo.root().to_path_buf();
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["checkout", "--", "index.html"])
        .status()
        .unwrap()
        .success();
    assert!(ok);

    ws.restore_file_from_save(&save, "index.html");
    ws.wait_until_idle();
    let content = std::fs::read_to_string(root.join("index.html")).unwrap();
    assert!(content.contains("Bienvenue chez nous"), "travail retrouvé");
}

#[test]
fn une_branche_supprimee_ressort_de_la_corbeille() {
    let mut ws = conflict_workspace("corbeille");
    let root = ws.repo.root().to_path_buf();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    // Du travail non commité sur une branche « essai », sauvegardé dans son ombre.
    git(&["switch", "-q", "-c", "essai"]);
    std::fs::write(root.join("idee.txt"), "une idée\n").unwrap();
    ws.tick();
    ws.wait_until_idle();
    std::fs::remove_file(root.join("idee.txt")).unwrap();
    git(&["switch", "-q", "main"]);

    ws.delete_branch("essai");
    ws.wait_until_idle();
    ws.repo.sweep_shadows(unix_now()).unwrap();
    open_tab(&mut ws, TimelineTab::Trash);
    let entry = ws.trash.first().cloned().expect("ombre en corbeille");
    assert_eq!(entry.branch, "essai");

    ws.keep_shadow(&entry);
    ws.wait_until_idle();
    assert!(ws.trash.first().is_some_and(|e| e.kept), "gardée");

    let entry = ws.trash.first().cloned().unwrap();
    ws.restore_branch_from_trash(&entry);
    ws.wait_until_idle();
    assert!(ws
        .tree
        .iter()
        .any(|n| n.branch.name == "essai" && n.archived.is_none()));
}

#[test]
fn un_projet_reclone_recupere_ses_sauvegardes_hors_du_depot() {
    let base = std::env::temp_dir().join(format!("rewind-gui-copies-{}", std::process::id()));
    let project = "https://exemple.fr/menu.git";
    let with_origin = |name: &str| {
        let mut ws = conflict_workspace(name);
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(ws.repo.root())
            .args(["remote", "add", "origin", project])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        ws.backup = Some(base.clone());
        ws
    };

    // Premier dossier : du travail non commité, sauvegardé et copié hors du dépôt.
    let mut first = with_origin("copie-a");
    std::fs::write(
        first.repo.root().join("menu.txt"),
        "Menu du jour : quiche\n",
    )
    .unwrap();
    first.tick();
    first.wait_until_idle();
    assert!(
        first.repo.backup_dir(&base).exists(),
        "copiée hors du dépôt"
    );

    // « Reclonage » : un autre dossier du même projet.
    let mut second = with_origin("copie-b");
    open_tab(&mut second, TimelineTab::Trash);
    assert_eq!(second.missing_backups, 1);

    second.import_backups();
    second.wait_until_idle();
    assert_eq!(second.missing_backups, 0);
    let entry = second.trash.first().cloned().expect("dans la corbeille");
    assert!(entry.kept);
    assert_eq!(entry.branch, "main");
}

#[test]
fn annuler_un_commit_envoye_propose_un_commit_inverse() {
    let mut ws = conflict_workspace("revert");
    let root = ws.repo.root().to_path_buf();
    // Un dépôt distant « nu » à côté, sur lequel main est envoyée.
    let remote = root.with_extension("distant");
    let _ = std::fs::remove_dir_all(&remote);
    std::fs::create_dir_all(&remote).unwrap();
    let git = |dir: &std::path::Path, args: &[&str]| {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@exemple.fr"])
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&remote, &["init", "-q", "--bare", "-b", "main"]);
    git(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&root, &["push", "-q", "-u", "origin", "main"]);

    // Un commit fait avec rewind, puis envoyé.
    std::fs::write(root.join("menu.txt"), "Menu du jour : soupe\n").unwrap();
    ws.stage_all();
    ws.wait_until_idle();
    ws.commit_message = "Soupe".to_string();
    ws.commit();
    ws.wait_until_idle();
    git(&root, &["push", "-q"]);

    // Annuler : rewind ne retire pas le commit, il propose le revert.
    ws.undo();
    ws.wait_until_idle();
    let Some(Dialog::Revert { commits, preview }) = ws.dialog.take() else {
        panic!("la fenêtre « Commit déjà envoyé » devait s'ouvrir");
    };
    assert_eq!(preview.commits[0].1, "Soupe");
    let menu = std::fs::read_to_string(root.join("menu.txt")).unwrap();
    assert_eq!(menu.trim_end(), "Menu du jour : soupe", "rien n'a bougé");

    ws.revert_commits(&commits);
    ws.wait_until_idle();
    assert!(ws.timeline[0].description.starts_with("Défaire « Soupe »"));
    let menu = std::fs::read_to_string(root.join("menu.txt")).unwrap();
    assert_eq!(
        menu.trim_end(),
        "Menu du jour : pizza",
        "le travail est défait"
    );
}
