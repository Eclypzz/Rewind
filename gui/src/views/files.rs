//! La page Fichiers : préparer et faire un commit.

use super::*;

pub(super) fn files_page(ui: &mut egui::Ui, ws: &mut Workspace) {
    let Some(status) = ws.status.clone() else {
        ui.label("Lecture du dépôt…");
        return;
    };
    if status.is_clean() {
        ui.vertical_centered(|ui| {
            ui.add_space(80.0);
            ui.label(RichText::new("✔ Rien à signaler").size(26.0).color(GREEN));
            ui.label(RichText::new("Tout ton travail est enregistré dans un commit.").color(DIM));
        });
        return;
    }

    let staged: Vec<FileEntry> = status.staged().cloned().collect();
    let unstaged: Vec<FileEntry> = status.unstaged().cloned().collect();
    let untracked: Vec<FileEntry> = status.untracked().cloned().collect();

    // Le geste à cliquer : « un clic sur un fichier le déplace dans l'autre colonne » ;
    // un clic droit propose de voir ses versions.
    let mut clicked: Option<FileClick> = None;
    ui.columns(3, |columns| {
        clicked = clicked
            .take()
            .or(file_column(
                &mut columns[0],
                "Prêts à commit",
                GREEN,
                &staged,
                true,
            ))
            .or(file_column(
                &mut columns[1],
                "Modifiés",
                YELLOW,
                &unstaged,
                false,
            ))
            .or(file_column(
                &mut columns[2],
                "Non suivis",
                TEAL,
                &untracked,
                false,
            ));
    });
    match clicked {
        Some(FileClick::Toggle(file, is_staged)) => ws.toggle_file(&file, is_staged),
        Some(FileClick::History(path)) => ws.open_file_history(&path),
        None => {}
    }

    ui.add_space(10.0);
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Tout indexer").clicked() {
            ws.stage_all();
        }
        ui.add(
            egui::TextEdit::singleline(&mut ws.commit_message)
                .hint_text("Message du commit")
                .desired_width(ui.available_width() - 110.0),
        );
        let can_commit = !staged.is_empty() && !ws.commit_message.trim().is_empty();
        let button =
            egui::Button::new(RichText::new("Commit").strong()).fill(GREEN.gamma_multiply(0.3));
        if ui.add_enabled(can_commit, button).clicked() {
            ws.commit();
        }
    });
}

/// Ce que l'utilisateur a fait sur un fichier de la page Fichiers.
enum FileClick {
    /// Clic : le déplacer dans l'autre colonne (le booléen : était-il indexé ?).
    Toggle(FileEntry, bool),
    /// Clic droit, « Voir ses versions ».
    History(String),
}

/// Une colonne de fichiers ; renvoie ce qui a été fait sur l'un d'eux.
fn file_column(
    ui: &mut egui::Ui,
    title: &str,
    color: Color32,
    files: &[FileEntry],
    staged: bool,
) -> Option<FileClick> {
    let mut clicked = None;
    ui.label(
        RichText::new(format!("{title}  ({})", files.len()))
            .strong()
            .color(color),
    );
    ui.label(
        RichText::new(if staged {
            "clic : retirer du commit"
        } else {
            "clic : préparer pour le commit"
        })
        .small()
        .color(DIM),
    );
    egui::ScrollArea::vertical()
        .id_salt(title)
        .max_height(ui.available_height() - 70.0)
        .show(ui, |ui| {
            for file in files {
                let change = if staged { file.index } else { file.worktree };
                let (symbol, label) = match change {
                    Some(change) => (change.symbol().to_string(), change.label()),
                    None => ("?".to_string(), "nouveau"),
                };
                let symbol_color = match change {
                    Some(Change::Added) | None => GREEN,
                    Some(Change::Deleted) => RED,
                    _ => YELLOW,
                };
                let mut job = egui::text::LayoutJob::default();
                job.append(&format!("{symbol}  "), 0.0, text_format(symbol_color));
                job.append(&file.path, 0.0, text_format(TEXT));
                job.append(&format!("   {label}"), 0.0, text_format(DIM));
                let button = egui::Button::new(job)
                    .fill(SURFACE)
                    .min_size(Vec2::new(ui.available_width(), 30.0));
                let response = ui.add(button);
                if response.clicked() {
                    clicked = Some(FileClick::Toggle(file.clone(), staged));
                }
                response.context_menu(|ui| {
                    if ui.button("⟲ Voir ses versions").clicked() {
                        clicked = Some(FileClick::History(file.path.clone()));
                        ui.close_menu();
                    }
                });
            }
        });
    clicked
}
