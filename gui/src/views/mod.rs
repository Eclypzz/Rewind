//! Le dessin de l'application : l'accueil, l'en-tête, les pages et les fenêtres.
//!
//! egui fonctionne en « mode immédiat » : à chaque image, on redécrit toute
//! l'interface à partir de l'état. Un bouton, c'est `if ui.button("…").clicked()` :
//! on dessine et on réagit au même endroit. Pas d'objets à garder synchronisés.
//!
//! Ici : le cadre commun (en-tête, menu, barre du bas). Chaque page a son fichier.

use eframe::egui::{
    self, epaint::CubicBezierShape, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2,
    RichText, Sense, Stroke, Vec2,
};
use rewind_core::{
    BisectCulprit, BisectStep, Change, ConflictFile, DiffLine, DiffLineKind, FileEntry, MergeState,
    RestorePreview, Side, TrashEntry, TRASH_DAYS,
};

use crate::state::{relative_time, Chooser, Dialog, FileView, Page, TimelineTab, Workspace};
use crate::theme::*;
use crate::tree_layout::layout;

// Un fichier par page : `mod` déclare un sous-module, dont le code est dans
// `views/<nom>.rs`. Ils voient tout ce qui est déclaré ici (`use super::*`).
mod assemble;
mod bisect;
mod chooser;
mod conflicts;
mod dialogs;
mod file_history;
mod files;
mod motion;
mod timeline;
mod tree;

use assemble::assemble_page;
use bisect::bisect_page;
pub use chooser::{chooser, ChooserAction};
use conflicts::conflicts_page;
use dialogs::dialogs;
use file_history::file_history_page;
use files::files_page;
use timeline::timeline_page;
use tree::tree_page;

// ------------------------------------------------------------- Dépôt ouvert

/// Dessine un dépôt ouvert. Renvoie vrai si l'utilisateur veut changer de dépôt.
pub fn workspace(ctx: &egui::Context, ws: &mut Workspace) -> bool {
    let mut change_repo = false;

    egui::TopBottomPanel::top("en-tete")
        .frame(egui::Frame::default().fill(PANEL).inner_margin(12.0))
        .show(ctx, |ui| change_repo = header(ui, ws));

    egui::TopBottomPanel::bottom("message")
        .frame(egui::Frame::default().fill(PANEL).inner_margin(8.0))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                // Pendant une action, un petit indicateur tourne : rewind travaille.
                if ws.is_acting() {
                    ui.add(egui::Spinner::new().size(14.0).color(BLUE));
                }
                match &ws.notice {
                    Some(notice) => {
                        // Chaque nouveau message glisse depuis la gauche en apparaissant.
                        let t = motion::appear(ui.ctx(), "message", &notice.text);
                        ui.set_opacity(t);
                        ui.add_space((1.0 - t) * 18.0);
                        let (symbol, color) = if notice.ok {
                            ("✔", GREEN)
                        } else {
                            ("⚠", RED)
                        };
                        ui.label(RichText::new(format!("{symbol} {}", notice.text)).color(color));
                    }
                    None => {
                        ui.label(RichText::new("Chaque action est annulable.").color(DIM));
                    }
                }
            });
        });

    egui::SidePanel::left("navigation")
        .resizable(false)
        .exact_width(170.0)
        .frame(egui::Frame::default().fill(PANEL).inner_margin(12.0))
        .show(ctx, |ui| navigation(ui, ws));

    egui::CentralPanel::default()
        .frame(egui::Frame::default().fill(BACKGROUND).inner_margin(16.0))
        .show(ctx, |ui| {
            // Changer de page : la nouvelle apparaît en fondu, en remontant un peu.
            let t = motion::appear(ctx, "page", ws.page);
            ui.set_opacity(t);
            ui.add_space((1.0 - t) * 14.0);
            show_page(ui, ws);
        });

    dialogs(ctx, ws);
    change_repo
}

/// Dessine la page choisie.
fn show_page(ui: &mut egui::Ui, ws: &mut Workspace) {
    match ws.page {
        Page::Files => files_page(ui, ws),
        Page::Tree => tree_page(ui, ws),
        Page::Timeline => timeline_page(ui, ws),
        Page::Conflicts => conflicts_page(ui, ws),
        Page::FileHistory => file_history_page(ui, ws),
        Page::Bisect => bisect_page(ui, ws),
        Page::Assemble => assemble_page(ui, ws),
    }
}

/// L'en-tête : dépôt, branche, distant, et les actions globales.
fn header(ui: &mut egui::Ui, ws: &mut Workspace) -> bool {
    let mut change_repo = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("rewind").size(20.0).strong().color(BLUE));
        ui.label(RichText::new(ws.repo.name()).size(20.0).strong());
        ui.separator();
        if let Some(status) = &ws.status {
            let branch = &status.branch;
            let name = if branch.detached {
                "HEAD détachée".to_string()
            } else {
                branch.head.clone()
            };
            ui.label(RichText::new(format!("🔀 {name}")).color(GREEN).strong());
            match &branch.upstream {
                Some(upstream) => {
                    let sync = match (branch.ahead, branch.behind) {
                        (0, 0) => "✔ à jour".to_string(),
                        (a, 0) => format!("⬆ {a} à envoyer"),
                        (0, b) => format!("⬇ {b} à récupérer"),
                        (a, b) => format!("⬆ {a} · ⬇ {b}"),
                    };
                    ui.label(RichText::new(format!("{upstream}  {sync}")).color(DIM));
                }
                None => {
                    ui.label(RichText::new("pas de distant suivi").color(DIM));
                }
            }
        }
        if let Some(saved) = ws.last_save {
            ui.label(
                RichText::new(format!("· ombre sauvegardée {}", relative_time(saved))).color(DIM),
            );
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Autre dépôt").clicked() {
                change_repo = true;
            }
            if ui.button("⬆ Envoyer").clicked() {
                ws.ask_push();
            }
            if ui.button("⬇ Récupérer").clicked() {
                ws.pull();
            }
            if ui.button("⟳ Actualiser").clicked() {
                ws.fetch();
            }
            if let Some(last) = ws.timeline.first() {
                let undo = egui::Button::new(RichText::new("⟲ Annuler").strong())
                    .fill(BLUE.gamma_multiply(0.25));
                if ui.add(undo).on_hover_text(&last.description).clicked() {
                    ws.dialog = Some(Dialog::ConfirmUndo {
                        description: last.description.clone(),
                    });
                }
            }
        });
    });
    if matches!(ws.bisect, Some(BisectStep::Testing { .. })) && ws.page != Page::Bisect {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(
                    "⚠ Recherche du commit fautif en cours : ton dossier montre une ancienne version.",
                )
                .color(YELLOW),
            );
            if ui.button("Reprendre la recherche").clicked() {
                ws.page = Page::Bisect;
            }
        });
    }
    if let Some(merge) = &ws.merge {
        if ws.page != Page::Conflicts {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "⚠ Fusion de {} en cours : {} conflit(s) à résoudre.",
                        merge.source,
                        merge.conflicts.len()
                    ))
                    .color(YELLOW),
                );
                if ui.button("Résoudre les conflits").clicked() {
                    ws.page = Page::Conflicts;
                }
            });
        }
    }
    change_repo
}

fn navigation(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.add_space(6.0);
    // La place de la page choisie, pour y faire glisser l'indicateur ensuite.
    let mut selected_rect = None;
    for (page, label) in [
        (Page::Files, "📄  Fichiers"),
        (Page::Tree, "🌳  Arbre du projet"),
        (Page::Timeline, "🕘  Chronologie"),
        (Page::FileHistory, "⟲  Versions d'un fichier"),
        (Page::Bisect, "⏵  Commit fautif"),
        (Page::Assemble, "★  Assembler"),
        (Page::Conflicts, "⚠  Conflits"),
    ] {
        // La page des conflits n'existe que pendant une fusion.
        if page == Page::Conflicts && ws.merge.is_none() {
            continue;
        }
        let selected = ws.page == page;
        let button = egui::Button::new(RichText::new(label).size(15.0))
            .fill(if selected {
                SURFACE
            } else {
                Color32::TRANSPARENT
            })
            .min_size(Vec2::new(ui.available_width(), 34.0));
        let response = ui.add(button);
        if selected {
            selected_rect = Some(response.rect);
        }
        if response.clicked() {
            ws.go_to(page);
        }
    }

    // L'indicateur : une petite barre bleue qui glisse jusqu'à la page choisie.
    if let Some(rect) = selected_rect {
        let y = motion::follow(ui.ctx(), "indicateur-de-page", rect.center().y);
        let bar = egui::Rect::from_center_size(
            Pos2::new(rect.left() - 6.0, y),
            Vec2::new(4.0, rect.height() * 0.6),
        );
        ui.painter().rect_filled(bar, CornerRadius::same(2), BLUE);
    }
}

fn text_format(color: Color32) -> egui::TextFormat {
    egui::TextFormat {
        font_id: FontId::proportional(14.0),
        color,
        ..Default::default()
    }
}
