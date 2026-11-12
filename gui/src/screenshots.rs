//! Captures de l'interface, dessinées en mémoire (sans écran) par egui_kittest.
//!
//! Pour régénérer les images du README :
//! `cargo test -p rewind-gui -- --ignored capturer_l_interface`

use std::path::Path;

use eframe::egui::{self, Vec2};
// `Queryable` : le trait qui ajoute la recherche d'un élément par son texte.
use egui_kittest::{kittest::Queryable, Harness};
use rewind_core::{create_sandbox, Repo};

use crate::state::{Page, TimelineTab, Workspace};
use crate::{theme, views};

/// Dessine une page du bac à sable et l'enregistre en PNG.
fn capture(workspace: Workspace, page: Page, path: &Path) {
    let mut workspace = workspace;
    workspace.page = page;
    let mut harness = Harness::builder()
        .with_size(Vec2::new(1240.0, 760.0))
        .build_state(
            |ctx: &egui::Context, ws: &mut Workspace| {
                theme::apply(ctx);
                views::workspace(ctx, ws);
            },
            workspace,
        );
    harness.run();
    let image = harness.render().expect("rendu en mémoire");
    image.save(path).expect("enregistrement de la capture");
}

#[test]
#[ignore]
fn capturer_l_interface() {
    let parent = std::env::temp_dir().join(format!(
        "rewind-captures-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&parent).unwrap();
    let dir = create_sandbox(&parent).unwrap();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    std::fs::create_dir_all(&docs).unwrap();

    // Quelques actions, pour que la chronologie ne soit pas vide.
    let mut workspace = Workspace::new(Repo::discover(&dir).unwrap());
    // Les actions tournent en arrière-plan : on attend chacune.
    workspace.stage_all();
    workspace.wait_until_idle();
    workspace.undo();
    workspace.wait_until_idle();
    let entry = workspace.repo.status().unwrap().files[0].clone();
    workspace.toggle_file(&entry, false);
    workspace.wait_until_idle();
    workspace.select_branch("connexion");

    for (page, name) in [
        (Page::Files, "gui-fichiers.png"),
        (Page::Tree, "gui-arbre.png"),
        (Page::Timeline, "gui-chronologie.png"),
    ] {
        let ws = Workspace::new(Repo::discover(&dir).unwrap());
        let mut ws = ws;
        ws.select_branch("connexion");
        // Les versions arrivent en arrière-plan : la capture attend une relecture complète.
        ws.refresh();
        capture(ws, page, &docs.join(name));
        println!("Capture écrite : {}", docs.join(name).display());
    }
    // Les versions d'un fichier du bac à sable, comparées à la version d'avant.
    let mut ws = Workspace::new(Repo::discover(&dir).unwrap());
    ws.open_file_history("panier.js");
    ws.wait_until_idle();
    let path = docs.join("gui-versions.png");
    capture(ws, Page::FileHistory, &path);
    println!("Capture écrite : {}", path.display());

    // L'historique Git, avec le commit perdu du bac à sable.
    let mut ws = Workspace::new(Repo::discover(&dir).unwrap());
    ws.go_to(Page::Timeline);
    ws.set_timeline_tab(TimelineTab::Git);
    ws.wait_until_idle();
    let path = docs.join("gui-historique.png");
    capture(ws, Page::Timeline, &path);
    println!("Capture écrite : {}", path.display());

    // L'assemblage : connexion v1 + la dernière version de couleurs, aperçu calculé.
    let mut ws = Workspace::new(Repo::discover(&dir).unwrap());
    ws.start_assembly("connexion");
    ws.wait_until_idle();
    ws.assembly_choose_version(0, 0);
    ws.assembly_choose_branch(1, "couleurs");
    ws.wait_until_idle();
    let last = ws.assembly.versions[1].len() - 1;
    ws.assembly_choose_version(1, last);
    ws.wait_until_idle();
    let path = docs.join("gui-assembler.png");
    capture(ws, Page::Assemble, &path);
    println!("Capture écrite : {}", path.display());

    // Une recherche du commit fautif en cours, sur un autre bac à sable.
    let ws = crate::state::tests::sandbox_bisect("capture-bisect");
    let path = docs.join("gui-commit-fautif.png");
    capture(ws, Page::Bisect, &path);
    println!("Capture écrite : {}", path.display());

    // La page des conflits, sur un petit dépôt qui en contient un.
    let mut ws = crate::state::tests::conflict_workspace("capture");
    ws.merge("f1");
    ws.wait_until_idle();
    let path = docs.join("gui-conflits.png");
    capture(ws, Page::Conflicts, &path);
    println!("Capture écrite : {}", path.display());
    std::fs::remove_dir_all(parent).ok();
}

/// La page des conflits, pilotée par de vrais clics sur l'interface dessinée en mémoire.
#[test]
fn les_conflits_se_resolvent_a_la_souris() {
    let mut ws = crate::state::tests::conflict_workspace("souris");
    ws.merge("f1");
    ws.wait_until_idle();
    let mut harness = Harness::builder()
        .with_size(Vec2::new(1240.0, 760.0))
        .build_state(
            |ctx: &egui::Context, ws: &mut Workspace| {
                theme::apply(ctx);
                views::workspace(ctx, ws);
            },
            ws,
        );
    harness.run();
    // Les deux versions sont affichées côte à côte.
    harness.get_by_label("Menu du jour : pizza");
    harness.get_by_label("Menu du jour : salade");

    harness.get_by_label("Garder leur version").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    harness.run();
    harness.get_by_label("✔ Terminer la fusion").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    assert!(harness.state().merge.is_none(), "fusion terminée");
}

/// La page des versions d'un fichier, pilotée à la souris : choisir le fichier,
/// reculer d'une version, puis y revenir.
#[test]
fn les_versions_d_un_fichier_se_parcourent_a_la_souris() {
    let mut ws = crate::state::tests::conflict_workspace("souris-versions");
    ws.page = Page::FileHistory;
    let mut harness = Harness::builder()
        .with_size(Vec2::new(1240.0, 760.0))
        .build_state(
            |ctx: &egui::Context, ws: &mut Workspace| {
                theme::apply(ctx);
                views::workspace(ctx, ws);
            },
            ws,
        );
    harness.run();
    harness.get_by_label("menu.txt").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    harness.run();
    harness.get_by_label("Pizza");

    harness.get_by_label("Précédente").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    harness.run();
    harness.get_by_label("Menu");
    harness.get_by_label("⟲ Revenir à cette version").click();
    harness.run();
    harness.get_by_label("Revenir à cette version").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    let root = harness.state().repo.root().to_path_buf();
    let content = std::fs::read_to_string(root.join("menu.txt")).unwrap();
    assert_eq!(content.trim_end(), "Menu du jour");
}

/// La recherche du commit fautif, pilotée à la souris : mode automatique, puis le
/// coupable affiché.
#[test]
fn le_commit_fautif_se_trouve_a_la_souris() {
    let mut ws = crate::state::tests::sandbox_bisect("souris-bisect");
    ws.page = Page::Bisect;
    let mut harness = Harness::builder()
        .with_size(Vec2::new(1240.0, 760.0))
        .build_state(
            |ctx: &egui::Context, ws: &mut Workspace| {
                theme::apply(ctx);
                views::workspace(ctx, ws);
            },
            ws,
        );
    harness.run();
    harness.get_by_label("Lancer le mode automatique").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    harness.run();
    harness.get_by_label("Coupable trouvé");
    harness.get_by_label("Optimisation du calcul du panier");
}

/// La confirmation d'un rebase, validée d'un clic.
#[test]
fn le_rebase_se_confirme_a_la_souris() {
    let mut ws = crate::state::tests::rebase_workspace("souris-rebase");
    ws.ask_rebase("main");
    let mut harness = Harness::builder()
        .with_size(Vec2::new(1240.0, 760.0))
        .build_state(
            |ctx: &egui::Context, ws: &mut Workspace| {
                theme::apply(ctx);
                views::workspace(ctx, ws);
            },
            ws,
        );
    harness.run();
    harness.get_by_label("Rebaser").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    let root = harness.state().repo.root().to_path_buf();
    let menu = std::fs::read_to_string(root.join("menu.txt")).unwrap();
    assert_eq!(menu.trim_end(), "Menu du jour : pizza");
}

/// Les onglets de la chronologie se choisissent à la souris, et leur contenu suit.
#[test]
fn les_onglets_de_la_chronologie_se_choisissent_a_la_souris() {
    let parent = std::env::temp_dir().join(format!("rewind-gui-onglets-{}", std::process::id()));
    std::fs::create_dir_all(&parent).unwrap();
    let dir = create_sandbox(&parent).unwrap();
    let mut ws = Workspace::new(Repo::discover(&dir).unwrap());
    ws.go_to(Page::Timeline);
    let mut harness = Harness::builder()
        .with_size(Vec2::new(1240.0, 760.0))
        .build_state(
            |ctx: &egui::Context, ws: &mut Workspace| {
                theme::apply(ctx);
                views::workspace(ctx, ws);
            },
            ws,
        );
    harness.run();
    harness.get_by_label("Historique Git").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    harness.run();
    assert_eq!(harness.state().timeline_tab, TimelineTab::Git);
    // Le commit perdu du bac à sable est signalé, avec de quoi y revenir.
    assert!(harness.state().git_history.iter().any(|e| e.lost));
    harness
        .get_all_by_label("Revenir ici")
        .next()
        .expect("bouton");

    harness.get_by_label("Corbeille").click();
    // Le clic lance un travail en arrière-plan (et, pour une action, l'indicateur
    // d'activité, qui tourne sans arrêt) : une image, puis on attend qu'il finisse.
    harness.step();
    harness.state_mut().wait_until_idle();
    harness.run();
    harness.get_by_label("La corbeille est vide.");
}
