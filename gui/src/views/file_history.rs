//! La page Versions d'un fichier : la barre de temps et les différences.

use super::*;

/// Nombre maximum de lignes de texte affichées (au-delà, l'affichage ralentirait).
const MAX_LINES: usize = 3_000;

/// À gauche, les fichiers suivis ; à droite, les versions du fichier choisi,
/// avec une barre de temps pour voyager de l'une à l'autre.
pub(super) fn file_history_page(ui: &mut egui::Ui, ws: &mut Workspace) {
    let list_width = 260.0;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(list_width);
            tracked_files_list(ui, ws);
        });
        ui.separator();
        ui.vertical(|ui| match ws.file_view.clone() {
            Some(view) => file_versions(ui, ws, &view),
            None => {
                ui.add_space(40.0);
                ui.label(RichText::new("Versions d'un fichier").size(18.0).strong());
                ui.label(
                    RichText::new(
                        "Choisis un fichier à gauche : tu verras toutes ses versions, ce que \
                         chacune a changé, et tu pourras revenir à n'importe laquelle.",
                    )
                    .color(DIM),
                );
                if ws.is_loading() {
                    ui.label(RichText::new("Lecture…").color(DIM));
                }
            }
        });
    });
}

/// La liste des fichiers suivis, avec un champ pour la filtrer.
fn tracked_files_list(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.add(
        egui::TextEdit::singleline(&mut ws.file_filter)
            .hint_text("Chercher un fichier…")
            .desired_width(f32::INFINITY),
    );
    ui.add_space(6.0);
    let filter = ws.file_filter.to_lowercase();
    let current = ws.file_view.as_ref().map(|v| v.path.clone());
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .id_salt("fichiers-suivis")
        .show(ui, |ui| {
            for path in ws
                .tracked
                .iter()
                .filter(|p| p.to_lowercase().contains(&filter))
            {
                let selected = current.as_deref() == Some(path.as_str());
                if ui.selectable_label(selected, path).clicked() {
                    chosen = Some(path.clone());
                }
            }
        });
    if let Some(path) = chosen {
        ws.open_file_history(&path);
    }
}

/// Le fichier choisi : la barre de temps, la version choisie et son texte.
fn file_versions(ui: &mut egui::Ui, ws: &mut Workspace, view: &FileView) {
    let Some(version) = view.versions.get(view.selected) else {
        return;
    };
    let last = view.versions.len() - 1;
    ui.label(RichText::new(&view.path).size(18.0).strong());
    ui.label(RichText::new(format!("{} version(s)", view.versions.len())).color(DIM));
    ui.add_space(8.0);

    // La barre de temps : de la plus ancienne (à gauche) à la plus récente.
    let mut selected = view.selected;
    let mut base = view.base;
    let mut show_content = view.show_content;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(selected > 0, egui::Button::new("Précédente"))
            .clicked()
        {
            selected -= 1;
        }
        ui.spacing_mut().slider_width = (ui.available_width() - 120.0).max(120.0);
        ui.add(egui::Slider::new(&mut selected, 0..=last).show_value(false));
        if ui
            .add_enabled(selected < last, egui::Button::new("Suivante"))
            .clicked()
        {
            selected += 1;
        }
    });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("v{}", version.number))
                .size(18.0)
                .strong()
                .color(BLUE),
        );
        ui.label(RichText::new(&version.subject).size(16.0).strong());
        if view.selected == last {
            ui.label(RichText::new("la plus récente").color(GREEN));
        }
    });
    ui.label(
        RichText::new(format!(
            "{} · {} · {}",
            version.short,
            version.author,
            relative_time(version.timestamp)
        ))
        .color(DIM),
    );

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut show_content, false, "Ce qu'elle a changé");
        ui.selectable_value(&mut show_content, true, "Le fichier entier");
        if !show_content {
            ui.separator();
            let label = match base.and_then(|b| view.versions.get(b)) {
                Some(b) => format!("comparée à v{}", b.number),
                None => "comparée à la version d'avant".to_string(),
            };
            egui::ComboBox::from_id_salt("comparer-avec")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut base, None, "la version d'avant");
                    for (i, other) in view.versions.iter().enumerate().rev() {
                        if i != view.selected {
                            let text = format!("v{} · {}", other.number, other.subject);
                            ui.selectable_value(&mut base, Some(i), text);
                        }
                    }
                });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("⟲ Revenir à cette version").clicked() {
                ws.dialog = Some(Dialog::RestoreFile {
                    path: view.path.clone(),
                    version: version.clone(),
                });
            }
        });
    });

    ui.add_space(6.0);
    egui::Frame::default()
        .fill(PANEL)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::both()
                .id_salt("texte-version")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if show_content {
                        for line in view.content.lines().take(MAX_LINES) {
                            ui.label(RichText::new(line).monospace());
                        }
                    } else if view.diff.is_empty() {
                        ui.label(RichText::new("Aucune différence.").color(DIM));
                    } else {
                        for line in view.diff.iter().take(MAX_LINES) {
                            diff_line(ui, line);
                        }
                    }
                });
        });

    // Un réglage a changé : on relit (en arrière-plan) ce qu'il faut afficher.
    if (selected, base, show_content) != (view.selected, view.base, view.show_content) {
        ws.show_file_version(selected, base, show_content);
    }
}

/// Une ligne de diff : ajoutée en vert, supprimée en rouge, en-tête de bloc en gris.
fn diff_line(ui: &mut egui::Ui, line: &DiffLine) {
    let (prefix, color) = match line.kind {
        DiffLineKind::Added => ("+ ", GREEN),
        DiffLineKind::Removed => ("- ", RED),
        DiffLineKind::Hunk => ("", DIM),
        DiffLineKind::Context => ("  ", TEXT),
    };
    ui.label(
        RichText::new(format!("{prefix}{}", line.text))
            .monospace()
            .color(color),
    );
}
