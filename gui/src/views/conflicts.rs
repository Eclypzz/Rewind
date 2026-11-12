//! La page Conflits : résoudre une fusion, fichier par fichier.

use super::*;

/// La résolution d'une fusion : chaque fichier en conflit, ses deux versions côte
/// à côte, et un bouton par décision.
pub(super) fn conflicts_page(ui: &mut egui::Ui, ws: &mut Workspace) {
    // Une copie : on lit la fusion tout en appelant des actions qui modifient `ws`.
    let Some(merge) = ws.merge.clone() else {
        ui.label(RichText::new("Aucune fusion en cours.").color(DIM));
        return;
    };
    ui.label(
        RichText::new(format!("Fusion de {} dans {}", merge.source, merge.target))
            .size(18.0)
            .strong(),
    );
    ui.label(
        RichText::new(
            "Les deux branches ont modifié les mêmes lignes : Git ne peut pas choisir à ta \
             place. Pour chaque fichier, garde une version, ou corrige-le toi-même.",
        )
        .color(DIM),
    );
    ui.add_space(8.0);

    let mut chosen: Option<(String, ConflictChoice)> = None;
    egui::ScrollArea::vertical()
        .max_height(ui.available_height() - 60.0)
        .show(ui, |ui| {
            if merge.conflicts.is_empty() {
                ui.label(
                    RichText::new("✔ Tous les conflits sont résolus : tu peux terminer la fusion.")
                        .size(16.0)
                        .color(GREEN),
                );
            }
            for file in &merge.conflicts {
                if let Some(choice) = conflict_card(ui, &merge, file) {
                    chosen = Some((file.path.clone(), choice));
                }
                ui.add_space(8.0);
            }
            if !merge.resolved.is_empty() {
                ui.label(
                    RichText::new(format!("Déjà résolus : {}", merge.resolved.join(", ")))
                        .color(DIM),
                );
            }
        });

    ui.separator();
    ui.horizontal(|ui| {
        let finish = egui::Button::new(RichText::new("✔ Terminer la fusion").strong())
            .fill(GREEN.gamma_multiply(0.3));
        if ui.add_enabled(merge.conflicts.is_empty(), finish).clicked() {
            ws.merge_continue();
        }
        if ui.button("Abandonner la fusion").clicked() {
            ws.dialog = Some(Dialog::AbortMerge);
        }
    });

    match chosen {
        Some((path, ConflictChoice::Keep(side))) => ws.resolve_conflict(&path, side),
        Some((path, ConflictChoice::Open)) => ws.open_file(&path),
        Some((path, ConflictChoice::Fixed)) => ws.mark_resolved(&path),
        None => {}
    }
}

/// Ce que l'utilisateur décide pour un fichier en conflit.
enum ConflictChoice {
    Keep(Side),
    Open,
    Fixed,
}

/// Le nombre maximum d'endroits en conflit montrés par fichier.
const HUNKS_SHOWN: usize = 3;

/// Un fichier en conflit : ses deux versions côte à côte et les boutons de décision.
fn conflict_card(
    ui: &mut egui::Ui,
    merge: &MergeState,
    file: &ConflictFile,
) -> Option<ConflictChoice> {
    let mut choice = None;
    egui::Frame::default()
        .fill(PANEL)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&file.path).size(16.0).strong().color(RED));
            if file.hunks.is_empty() {
                ui.label(
                    RichText::new(
                        "Supprimé d'un côté, modifié de l'autre : choisis la version à garder.",
                    )
                    .color(DIM),
                );
            } else {
                ui.label(
                    RichText::new(format!("{} endroit(s) en conflit", file.hunks.len())).color(DIM),
                );
            }
            for hunk in file.hunks.iter().take(HUNKS_SHOWN) {
                ui.add_space(4.0);
                // `columns` : deux colonnes de même largeur, comme un comparateur.
                ui.columns(2, |columns| {
                    hunk_side(
                        &mut columns[0],
                        &format!("Ta version ({})", merge.target),
                        &hunk.ours,
                        BLUE,
                    );
                    hunk_side(
                        &mut columns[1],
                        &format!("Leur version ({})", merge.source),
                        &hunk.theirs,
                        MAUVE,
                    );
                });
            }
            if file.hunks.len() > HUNKS_SHOWN {
                ui.label(
                    RichText::new(format!(
                        "… et {} autre(s) endroit(s)",
                        file.hunks.len() - HUNKS_SHOWN
                    ))
                    .color(DIM),
                );
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Garder ma version").clicked() {
                    choice = Some(ConflictChoice::Keep(Side::Ours));
                }
                if ui.button("Garder leur version").clicked() {
                    choice = Some(ConflictChoice::Keep(Side::Theirs));
                }
                ui.separator();
                if ui.button("Ouvrir pour corriger").clicked() {
                    choice = Some(ConflictChoice::Open);
                }
                if ui
                    .button("C'est corrigé")
                    .on_hover_text("Après avoir corrigé le fichier et retiré les marqueurs <<<<<<<")
                    .clicked()
                {
                    choice = Some(ConflictChoice::Fixed);
                }
            });
        });
    choice
}

/// Une version d'un endroit en conflit, en police à chasse fixe.
fn hunk_side(ui: &mut egui::Ui, title: &str, lines: &[String], color: Color32) {
    ui.label(RichText::new(title).strong().color(color));
    egui::Frame::default()
        .fill(BACKGROUND)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let text = if lines.is_empty() {
                "(rien : ces lignes sont supprimées)".to_string()
            } else {
                lines.join("\n")
            };
            ui.label(RichText::new(text).monospace());
        });
}
