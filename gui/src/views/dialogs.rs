//! Les fenêtres de confirmation, centrées par-dessus la page.

use super::*;

/// Les fenêtres de confirmation, centrées par-dessus la page.
pub(super) fn dialogs(ctx: &egui::Context, ws: &mut Workspace) {
    let Some(dialog) = ws.dialog.take() else {
        return;
    };
    // Par défaut la fenêtre reste ouverte ; une réponse la referme.
    let mut keep = true;
    let window = |title: &str| {
        egui::Window::new(RichText::new(title).strong())
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .min_width(420.0)
    };

    let dialog = match dialog {
        Dialog::ConfirmUndo { description } => {
            window("Annuler ?").show(ctx, |ui| {
                ui.label("Annuler cette action ?");
                ui.label(RichText::new(format!("⏵ {description}")).strong());
                ui.label(
                    RichText::new("L'état actuel est sauvegardé avant : tu pourras rétablir.")
                        .color(DIM),
                );
                match yes_no(ui, "Annuler l'action") {
                    Some(true) => {
                        keep = false;
                        ws.undo();
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::ConfirmUndo { description }
        }
        Dialog::Rewind { entry, preview } => {
            window("Revenir en arrière ?").show(ctx, |ui| {
                ui.label("Revenir à l'état juste avant :");
                ui.label(RichText::new(format!("⏵ {}", entry.description)).strong());
                preview_ui(ui, &preview);
                match yes_no(ui, "Revenir") {
                    Some(true) => {
                        keep = false;
                        ws.rewind(&entry);
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::Rewind { entry, preview }
        }
        Dialog::CreateBranch { from, mut name } => {
            window("Nouvelle branche").show(ctx, |ui| {
                ui.label(format!("Créer une branche depuis {from} :"));
                let field =
                    ui.add(egui::TextEdit::singleline(&mut name).hint_text("nom de la branche"));
                field.request_focus();
                let entered = ui.input(|i| i.key_pressed(egui::Key::Enter));
                match yes_no(ui, "Créer") {
                    Some(true) => {
                        keep = false;
                        ws.create_branch(&name, &from);
                    }
                    Some(false) => keep = false,
                    None if entered && !name.trim().is_empty() => {
                        keep = false;
                        ws.create_branch(&name, &from);
                    }
                    None => {}
                }
            });
            Dialog::CreateBranch { from, name }
        }
        Dialog::ConfirmDelete { branch } => {
            window("Supprimer ?").show(ctx, |ui| {
                ui.label(format!("Supprimer la branche {branch} ?"));
                ui.label(
                    RichText::new("Son travail reste sauvegardé : tu pourras annuler.").color(DIM),
                );
                match yes_no(ui, "Supprimer") {
                    Some(true) => {
                        keep = false;
                        ws.delete_branch(&branch);
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::ConfirmDelete { branch }
        }
        Dialog::Merge { preview } => {
            window("Fusionner ?").show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Fusionner {} dans {} ?",
                        preview.source, preview.target
                    ))
                    .strong(),
                );
                ui.label(
                    RichText::new(format!("{} commit(s) apporté(s) :", preview.commits.len()))
                        .color(DIM),
                );
                for subject in preview.commits.iter().rev().take(6) {
                    ui.label(RichText::new(format!("  + {subject}")).color(GREEN));
                }
                ui.label(
                    RichText::new(format!("{} fichier(s) modifié(s)", preview.changes.len()))
                        .color(DIM),
                );
                if preview.conflicts.is_empty() {
                    ui.label(RichText::new("✔ Aucun conflit").color(GREEN));
                } else {
                    ui.label(
                        RichText::new(format!(
                            "⚠ {} conflit(s) : {}. Tu les résoudras ici, fichier par fichier.",
                            preview.conflicts.len(),
                            preview.conflicts.join(", ")
                        ))
                        .color(RED),
                    );
                }
                match yes_no(ui, "Fusionner") {
                    Some(true) => {
                        keep = false;
                        ws.merge(&preview.source);
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::Merge { preview }
        }
        Dialog::Push { preview } => {
            window("Envoyer ?").show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("Envoyer {} sur {} ?", preview.branch, preview.target))
                        .strong(),
                );
                for subject in preview.commits.iter().rev().take(8) {
                    ui.label(RichText::new(format!("  ⬆ {subject}")).color(YELLOW));
                }
                ui.label(
                    RichText::new("⚠ Un envoi ne peut pas être annulé : d'autres pourront récupérer ces commits.")
                        .color(YELLOW),
                );
                match yes_no(ui, "Envoyer") {
                    Some(true) => {
                        keep = false;
                        ws.push();
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::Push { preview }
        }
        Dialog::AbortMerge => {
            window("Abandonner la fusion ?").show(ctx, |ui| {
                ui.label("Abandonner la fusion ?");
                ui.label(
                    RichText::new(
                        "Tout revient exactement comme avant de la lancer, \
                         y compris les conflits déjà résolus.",
                    )
                    .color(DIM),
                );
                match yes_no(ui, "Abandonner") {
                    Some(true) => {
                        keep = false;
                        ws.merge_abort();
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::AbortMerge
        }
        Dialog::Reset { entry, preview } => {
            window("Revenir sur ce commit ?").show(ctx, |ui| {
                ui.label("Ramener ta branche sur ce commit, fichiers compris :");
                ui.label(
                    RichText::new(format!("⏵ {} · {}", entry.short, entry.description)).strong(),
                );
                preview_ui(ui, &preview);
                ui.label(
                    RichText::new("L'état actuel est sauvegardé avant : tu pourras annuler.")
                        .color(DIM),
                );
                match yes_no(ui, "Revenir ici") {
                    Some(true) => {
                        keep = false;
                        ws.reset_to_commit(&entry.commit);
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::Reset { entry, preview }
        }
        Dialog::RestoreSave { save, preview } => {
            window("Restaurer la sauvegarde ?").show(ctx, |ui| {
                ui.label(format!(
                    "Sauvegarde {} de {}, {} :",
                    save.short,
                    save.branch,
                    relative_time(save.timestamp)
                ));
                preview_ui(ui, &preview);
                // Un fichier à la fois, si l'on ne veut pas tout remettre.
                if !preview.changes.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Ou seulement un fichier :").color(DIM));
                    for (_, path) in preview.changes.iter().take(8) {
                        if ui.button(format!("Restaurer {path}")).clicked() {
                            keep = false;
                            ws.restore_file_from_save(&save, path);
                        }
                    }
                }
                ui.label(
                    RichText::new("Les commits ne bougent pas, et c'est annulable.").color(DIM),
                );
                match yes_no(ui, "Tout restaurer") {
                    Some(true) => {
                        keep = false;
                        ws.restore_save(&save);
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::RestoreSave { save, preview }
        }
        Dialog::Rebase { preview } => {
            window("Rebaser ?").show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("Rebaser {} sur {} ?", preview.branch, preview.onto))
                        .strong(),
                );
                ui.label(
                    RichText::new(format!(
                        "Tes {} commit(s) seront rejoués par-dessus le dernier commit de {}, \
                         comme si tu étais parti de là. L'historique reste droit.",
                        preview.commits.len(),
                        preview.onto
                    ))
                    .color(DIM),
                );
                for subject in preview.commits.iter().take(8) {
                    ui.label(RichText::new(format!("  ⟳ {subject}")).color(BLUE));
                }
                if !preview.likely_conflicts.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "⚠ Conflit probable dans {} : rewind ne laissera pas un rebase à \
                             moitié fait. Si ça coince, rien ne sera touché ; fais alors une \
                             fusion, dont tu peux résoudre les conflits.",
                            preview.likely_conflicts.join(", ")
                        ))
                        .color(YELLOW),
                    );
                }
                if preview.already_pushed {
                    ui.label(
                        RichText::new(
                            "⚠ Certains de ces commits sont déjà envoyés : après le rebase, \
                             l'envoi sera refusé (il faudrait forcer).",
                        )
                        .color(RED),
                    );
                }
                ui.label(RichText::new("Annulable : un clic sur Annuler remet tout.").color(DIM));
                match yes_no(ui, "Rebaser") {
                    Some(true) => {
                        keep = false;
                        ws.rebase(&preview.onto);
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::Rebase { preview }
        }
        Dialog::Revert { commits, preview } => {
            window("Commit déjà envoyé").show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Déjà envoyé sur le dépôt distant ({} commit(s)) :",
                        preview.commits.len()
                    ))
                    .strong(),
                );
                for (short, subject) in preview.commits.iter().take(8) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(short).monospace().color(YELLOW));
                        ui.label(subject);
                    });
                }
                ui.add_space(4.0);
                ui.label(
                    "Le retirer ici ne le retirerait pas de là-bas, et ta branche divergerait.",
                );
                ui.label(
                    RichText::new(
                        "Proposition : le défaire par un nouveau commit inverse (revert).",
                    )
                    .strong(),
                );
                ui.label(
                    RichText::new(format!("Fichiers concernés : {}", preview.files.join(", ")))
                        .color(DIM),
                );
                ui.label(
                    RichText::new("Il suffira ensuite de l'envoyer. Annulable, comme toujours.")
                        .color(DIM),
                );
                match yes_no(ui, "Défaire par un commit inverse") {
                    Some(true) => {
                        keep = false;
                        ws.revert_commits(&commits);
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::Revert { commits, preview }
        }
        Dialog::RestoreFile { path, version } => {
            window("Revenir à cette version ?").show(ctx, |ui| {
                ui.label(format!(
                    "Remettre {path} comme à la version {} ?",
                    version.number
                ));
                ui.label(
                    RichText::new(format!("⏵ {} « {} »", version.short, version.subject)).strong(),
                );
                ui.label(
                    RichText::new(
                        "Seul ce fichier change, et ton travail actuel est sauvegardé avant : \
                         tu pourras annuler.",
                    )
                    .color(DIM),
                );
                match yes_no(ui, "Revenir à cette version") {
                    Some(true) => {
                        keep = false;
                        ws.restore_file_version(&path, &version);
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            });
            Dialog::RestoreFile { path, version }
        }
    };
    if keep && ws.dialog.is_none() {
        ws.dialog = Some(dialog);
    }
}

/// Deux boutons : l'action, et « Non ». `Some(true)` : action, `Some(false)` : non.
fn yes_no(ui: &mut egui::Ui, action: &str) -> Option<bool> {
    ui.add_space(8.0);
    let mut answer = None;
    ui.horizontal(|ui| {
        let yes = egui::Button::new(RichText::new(action).strong()).fill(BLUE.gamma_multiply(0.35));
        if ui.add(yes).clicked() {
            answer = Some(true);
        }
        if ui.button("Non").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(false);
        }
    });
    answer
}

/// L'aperçu d'un retour en arrière : ce qui va changer.
fn preview_ui(ui: &mut egui::Ui, preview: &RestorePreview) {
    ui.add_space(6.0);
    if preview.is_empty() {
        ui.label(RichText::new("Aucun changement : tu es déjà dans cet état.").color(GREEN));
        return;
    }
    ui.label(RichText::new("Ce qui va changer :").strong());
    if let Some((from, to)) = &preview.branch {
        ui.label(format!("  Branche : {from} ⏵ {to}"));
    }
    if let Some((from, to)) = &preview.commit {
        ui.label(format!("  Commit : {from} ⏵ {to}"));
    }
    for (change, path) in preview.changes.iter().take(8) {
        let (text, color) = match change {
            Change::Added => (format!("  + {path}  sera recréé"), GREEN),
            Change::Deleted => (format!("  - {path}  sera supprimé"), RED),
            _ => (format!("  ~ {path}  sera modifié"), YELLOW),
        };
        ui.label(RichText::new(text).color(color));
    }
}
