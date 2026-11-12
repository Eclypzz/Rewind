//! La page Assembler : deux versions dans une branche d'essai.

use super::*;

/// Ce que l'utilisateur a choisi dans une colonne de l'assemblage.
enum AssemblyPick {
    Branch(usize, String),
    Version(usize, usize),
}

/// Assembler « la fonctionnalité 1 à la version 2 » avec « la fonctionnalité 2 à la
/// version 3 », deux versions qui n'ont jamais coexisté, dans une branche d'essai.
pub(super) fn assemble_page(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.label(RichText::new("Assembler deux versions").size(18.0).strong());
    ui.label(
        RichText::new(
            "Prends une fonctionnalité telle qu'elle était à une version, ajoute une autre \
             fonctionnalité à une autre version : rewind les assemble dans une nouvelle \
             branche d'essai. Tes branches ne sont pas touchées, et c'est annulable.",
        )
        .color(DIM),
    );
    ui.add_space(10.0);

    // Les branches proposées (sans les branches supprimées).
    let branches: Vec<String> = ws
        .tree
        .iter()
        .filter(|n| n.archived.is_none())
        .map(|n| n.branch.name.clone())
        .collect();
    let mut pick = None;
    ui.columns(2, |columns| {
        for (side, column) in columns.iter_mut().enumerate() {
            let title = if side == 0 {
                "1. La première fonctionnalité"
            } else {
                "2. Celle à y ajouter"
            };
            if let Some(chosen) = assembly_side(column, ws, side, title, &branches) {
                pick = Some(chosen);
            }
        }
    });
    match pick {
        Some(AssemblyPick::Branch(side, name)) => ws.assembly_choose_branch(side, &name),
        Some(AssemblyPick::Version(side, index)) => ws.assembly_choose_version(side, index),
        None => {}
    }

    ui.add_space(10.0);
    let (Some((_, first)), Some((_, second))) = (ws.assembly.choice(0), ws.assembly.choice(1))
    else {
        ui.label(RichText::new("Choisis une version de chaque côté.").color(DIM));
        return;
    };
    egui::Frame::default()
        .fill(PANEL)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("{first} + {second}"))
                    .size(16.0)
                    .strong(),
            );
            let Some(preview) = &ws.assembly.preview else {
                ui.label(RichText::new("Calcul de l'aperçu…").color(DIM));
                return;
            };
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
                    .color(YELLOW),
                );
            }
            ui.label(
                RichText::new(
                    "Git combine le texte : si une version a besoin d'un code qui n'existe que \
                     dans une autre, l'assemblage ne marchera pas. Teste la branche d'essai.",
                )
                .small()
                .color(DIM),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Branche d'essai :");
                ui.add(egui::TextEdit::singleline(&mut ws.assembly.name).desired_width(320.0));
                let ready = !ws.assembly.name.trim().is_empty();
                let button = egui::Button::new(RichText::new("★ Assembler").strong())
                    .fill(BLUE.gamma_multiply(0.35));
                if ui.add_enabled(ready, button).clicked() {
                    ws.assemble();
                }
            });
        });
}

/// Une colonne de l'assemblage : la branche, puis sa version.
fn assembly_side(
    ui: &mut egui::Ui,
    ws: &Workspace,
    side: usize,
    title: &str,
    branches: &[String],
) -> Option<AssemblyPick> {
    let mut pick = None;
    let draft = &ws.assembly;
    ui.label(RichText::new(title).strong());
    let current = draft.branches[side].clone();
    egui::ComboBox::from_id_salt(("assemblage-branche", side))
        .selected_text(current.as_deref().unwrap_or("choisir une branche"))
        .width(ui.available_width() - 20.0)
        .show_ui(ui, |ui| {
            for name in branches {
                if ui
                    .selectable_label(current.as_deref() == Some(name.as_str()), name)
                    .clicked()
                {
                    pick = Some(AssemblyPick::Branch(side, name.clone()));
                }
            }
        });
    if current.is_none() {
        return pick;
    }
    ui.add_space(4.0);
    if draft.versions[side].is_empty() {
        ui.label(RichText::new("Lecture des versions…").color(DIM));
        return pick;
    }
    egui::ScrollArea::vertical()
        .id_salt(("assemblage-versions", side))
        .max_height(220.0)
        .show(ui, |ui| {
            // La plus récente en haut.
            for (index, version) in draft.versions[side].iter().enumerate().rev() {
                let selected = draft.chosen[side] == Some(index);
                let text = format!("v{}  {}", version.number, version.subject);
                if ui.selectable_label(selected, text).clicked() {
                    pick = Some(AssemblyPick::Version(side, index));
                }
            }
        });
    pick
}
