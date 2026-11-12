//! La page Chronologie : actions rewind, historique Git, sauvegardes auto, corbeille.

use super::*;

pub(super) fn timeline_page(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.label(RichText::new("Chronologie").size(18.0).strong());
    // Les onglets : `selectable_value` met `tab` à jour quand on clique.
    let mut tab = ws.timeline_tab;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut tab, TimelineTab::Actions, "Actions rewind");
        ui.selectable_value(&mut tab, TimelineTab::Git, "Historique Git");
        ui.selectable_value(&mut tab, TimelineTab::Saves, "Sauvegardes auto");
        ui.selectable_value(&mut tab, TimelineTab::Trash, "Corbeille");
    });
    if tab != ws.timeline_tab {
        ws.set_timeline_tab(tab);
    }
    ui.add_space(6.0);
    // Changer d'onglet : son contenu apparaît en fondu.
    let t = motion::appear(ui.ctx(), "onglet", ws.timeline_tab);
    ui.set_opacity(t);
    ui.add_space((1.0 - t) * 10.0);
    match ws.timeline_tab {
        TimelineTab::Actions => actions_tab(ui, ws),
        TimelineTab::Git => git_history_tab(ui, ws),
        TimelineTab::Saves => saves_tab(ui, ws),
        TimelineTab::Trash => trash_tab(ui, ws),
    }
}

/// Une ligne de la chronologie : un symbole, une date, un texte, et un bouton.
/// Renvoie vrai si le bouton a été cliqué.
fn history_row(
    ui: &mut egui::Ui,
    highlight: bool,
    symbol: (&str, Color32),
    timestamp: u64,
    text: RichText,
    button: &str,
) -> bool {
    let mut clicked = false;
    egui::Frame::default()
        .fill(if highlight { SURFACE } else { PANEL })
        .corner_radius(CornerRadius::same(10))
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(symbol.0).color(symbol.1));
                ui.label(RichText::new(relative_time(timestamp)).color(DIM));
                ui.label(text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    clicked = ui.button(button).clicked();
                });
            });
        });
    ui.add_space(4.0);
    clicked
}

/// Les actions faites avec rewind : on peut revenir juste avant n'importe laquelle.
fn actions_tab(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.label(
        RichText::new("Toutes tes actions avec rewind. Reviens juste avant n'importe laquelle.")
            .color(DIM),
    );
    ui.add_space(8.0);
    if ws.timeline.is_empty() {
        ui.label(RichText::new("Aucune action pour l'instant.").color(DIM));
        return;
    }
    let mut chosen = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (i, entry) in ws.timeline.iter().enumerate() {
            let symbol = (if i == 0 { "⏵" } else { "○" }, MAUVE);
            let text = RichText::new(&entry.description).strong();
            if history_row(
                ui,
                i == 0,
                symbol,
                entry.timestamp,
                text,
                "Revenir juste avant",
            ) {
                chosen = Some(entry.clone());
            }
        }
    });
    if let Some(entry) = chosen {
        ws.ask_rewind(entry);
    }
}

/// Tout ce que la branche a vécu, même hors de rewind : de quoi retrouver un
/// commit « perdu » (effacé par un reset, une branche supprimée…).
fn git_history_tab(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.label(
        RichText::new(
            "Tous les déplacements de ta branche, même faits hors de rewind. Un commit \
             « perdu » n'est plus dans aucune branche : tu peux encore le récupérer.",
        )
        .color(DIM),
    );
    ui.add_space(8.0);
    if ws.git_history.is_empty() {
        ui.label(RichText::new(empty_or_loading(ws, "Aucun historique.")).color(DIM));
        return;
    }
    let mut chosen = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for entry in &ws.git_history {
            let (symbol, text) = if entry.lost {
                (
                    ("⚠", RED),
                    RichText::new(format!("{} · {}  (perdu)", entry.short, entry.description))
                        .color(RED),
                )
            } else {
                (
                    ("○", BLUE),
                    RichText::new(format!("{} · {}", entry.short, entry.description)),
                )
            };
            if history_row(ui, entry.lost, symbol, entry.timestamp, text, "Revenir ici") {
                chosen = Some(entry.clone());
            }
        }
    });
    if let Some(entry) = chosen {
        ws.ask_reset(entry);
    }
}

/// Les sauvegardes automatiques de la branche actuelle (toutes les 30 s, quand
/// il y a du travail non commité qui a changé).
fn saves_tab(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.label(
        RichText::new(
            "Toutes les 30 secondes, rewind sauvegarde ton travail non commité dans l'ombre \
             de la branche. Si tu as tout écrasé, reprends-le ici.",
        )
        .color(DIM),
    );
    ui.add_space(8.0);
    if ws.saves.is_empty() {
        let empty = "Aucune sauvegarde : rien n'a encore changé sans être commité.";
        ui.label(RichText::new(empty_or_loading(ws, empty)).color(DIM));
        return;
    }
    let mut chosen = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (i, save) in ws.saves.iter().enumerate() {
            let text = RichText::new(format!("Sauvegarde {} · {}", save.short, save.branch));
            if history_row(
                ui,
                i == 0,
                ("●", TEAL),
                save.timestamp,
                text,
                "Voir et restaurer",
            ) {
                chosen = Some(save.clone());
            }
        }
    });
    if let Some(save) = chosen {
        ws.ask_restore_save(save);
    }
}

/// Ce qu'on fait d'une ombre de la corbeille.
enum TrashChoice {
    Recreate(TrashEntry),
    Files(TrashEntry),
    Keep(TrashEntry),
}

/// Les ombres des branches supprimées : 7 jours pour récupérer leur travail.
fn trash_tab(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.label(
        RichText::new(format!(
            "Quand une branche est supprimée, sa dernière sauvegarde reste ici {TRASH_DAYS} \
             jours. Tu peux recréer la branche, reprendre ses fichiers, ou la garder."
        ))
        .color(DIM),
    );
    ui.add_space(8.0);
    // Projet recloné ou dossier recréé : des sauvegardes attendent hors du dépôt.
    if ws.missing_backups > 0 {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "⚠ {} sauvegarde(s) retrouvée(s) hors du dépôt (projet supprimé ou recloné ?)",
                    ws.missing_backups
                ))
                .color(YELLOW),
            );
            if ui.button("Les récupérer").clicked() {
                ws.import_backups();
            }
        });
        ui.add_space(6.0);
    }
    if ws.trash.is_empty() {
        ui.label(RichText::new(empty_or_loading(ws, "La corbeille est vide.")).color(DIM));
        return;
    }
    let now = crate::state::unix_now();
    let mut chosen = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for entry in &ws.trash {
            egui::Frame::default()
                .fill(PANEL)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("✝ {}", entry.branch)).strong());
                        let when = if entry.kept {
                            "gardée".to_string()
                        } else {
                            // Jours restants avant effacement, arrondis au-dessus.
                            let left = (entry.deleted_at + TRASH_DAYS * 86_400)
                                .saturating_sub(now)
                                .div_ceil(86_400);
                            format!(
                                "supprimée {} · encore {left} j",
                                relative_time(entry.deleted_at)
                            )
                        };
                        ui.label(RichText::new(when).color(DIM));
                    });
                    ui.horizontal(|ui| {
                        if ui.button("🔀 Recréer la branche").clicked() {
                            chosen = Some(TrashChoice::Recreate(entry.clone()));
                        }
                        if ui.button("Voir et reprendre ses fichiers").clicked() {
                            chosen = Some(TrashChoice::Files(entry.clone()));
                        }
                        if !entry.kept && ui.button("★ Garder").clicked() {
                            chosen = Some(TrashChoice::Keep(entry.clone()));
                        }
                    });
                });
            ui.add_space(4.0);
        }
    });
    match chosen {
        Some(TrashChoice::Recreate(entry)) => ws.restore_branch_from_trash(&entry),
        Some(TrashChoice::Files(entry)) => ws.ask_restore_save(entry.save),
        Some(TrashChoice::Keep(entry)) => ws.keep_shadow(&entry),
        None => {}
    }
}

/// « Lecture… » pendant le chargement, sinon le message de liste vide.
fn empty_or_loading<'a>(ws: &Workspace, empty: &'a str) -> &'a str {
    if ws.is_loading() {
        "Lecture…"
    } else {
        empty
    }
}
