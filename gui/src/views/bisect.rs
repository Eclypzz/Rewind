//! La page Commit fautif : la recherche par dichotomie.

use super::*;

/// La recherche du commit qui a cassé quelque chose : choisir la dernière version
/// qui marchait, puis répondre « ça marche ? » à chaque version proposée (ou
/// laisser rewind tester tout seul), jusqu'au coupable.
pub(super) fn bisect_page(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.label(
        RichText::new("Trouver le commit fautif")
            .size(18.0)
            .strong(),
    );
    match ws.bisect.clone() {
        None => bisect_pick_good(ui, ws),
        Some(BisectStep::Testing {
            commit,
            remaining,
            steps_left,
        }) => {
            ui.label(
                RichText::new(format!(
                    "{remaining} suspect(s) · au plus {steps_left} essai(s) restant(s)"
                ))
                .color(DIM),
            );
            ui.add_space(10.0);
            egui::Frame::default()
                .fill(PANEL)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(16.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label("Ton dossier montre maintenant cette version :");
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&commit.short).size(18.0).color(BLUE).strong());
                        ui.label(RichText::new(&commit.subject).size(18.0).strong());
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} · {}",
                            commit.author,
                            relative_time(commit.timestamp)
                        ))
                        .color(DIM),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        "Teste ton projet (lance-le, essaie ce qui est cassé), puis réponds :",
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let works = egui::Button::new(RichText::new("✔ Ça marche").strong())
                            .fill(GREEN.gamma_multiply(0.3));
                        if ui.add(works).clicked() {
                            ws.bisect_mark(true);
                        }
                        let broken = egui::Button::new(RichText::new("⚠ C'est cassé").strong())
                            .fill(RED.gamma_multiply(0.3));
                        if ui.add(broken).clicked() {
                            ws.bisect_mark(false);
                        }
                    });
                });
            ui.add_space(12.0);
            ui.label(RichText::new("Ou laisse rewind tester chaque version tout seul :").strong());
            ui.label(
                RichText::new(
                    "Une commande qui réussit quand le projet marche (par exemple tes tests).",
                )
                .color(DIM),
            );
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut ws.bisect_command)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(ui.available_width() - 200.0),
                );
                let ready = !ws.bisect_command.trim().is_empty();
                if ui
                    .add_enabled(ready, egui::Button::new("Lancer le mode automatique"))
                    .clicked()
                {
                    ws.bisect_run();
                }
            });
            ui.add_space(12.0);
            if ui.button("Abandonner la recherche").clicked() {
                ws.bisect_abort();
            }
        }
        Some(BisectStep::Found(culprit)) => bisect_found(ui, ws, &culprit),
    }
}

/// Avant la recherche : choisir la dernière version qui marchait.
fn bisect_pick_good(ui: &mut egui::Ui, ws: &mut Workspace) {
    ui.label(
        RichText::new(
            "Quelque chose marchait avant et ne marche plus ? rewind te montre des versions \
             intermédiaires, tu dis si elles marchent, et il trouve le commit coupable en \
             quelques essais (il coupe les suspects en deux à chaque fois).",
        )
        .color(DIM),
    );
    ui.add_space(10.0);
    ui.label(RichText::new("Quelle est la dernière version qui marchait ?").strong());
    if ws.good_versions.is_empty() {
        let text = if ws.is_loading() {
            "Lecture des versions…"
        } else {
            "Aucune version précédente sur cette branche."
        };
        ui.label(RichText::new(text).color(DIM));
        return;
    }
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .id_salt("versions-qui-marchaient")
        .show(ui, |ui| {
            for version in &ws.good_versions {
                let mut job = egui::text::LayoutJob::default();
                job.append(&format!("{}  ", version.short), 0.0, text_format(BLUE));
                job.append(&version.subject, 0.0, text_format(TEXT));
                job.append(
                    &format!("   {}", relative_time(version.timestamp)),
                    0.0,
                    text_format(DIM),
                );
                let button = egui::Button::new(job)
                    .fill(SURFACE)
                    .min_size(Vec2::new(ui.available_width(), 30.0));
                if ui.add(button).clicked() {
                    chosen = Some(version.commit.clone());
                }
            }
        });
    if let Some(commit) = chosen {
        ws.bisect_start(&commit);
    }
}

/// Le coupable trouvé : le commit et les fichiers qu'il a modifiés.
fn bisect_found(ui: &mut egui::Ui, ws: &mut Workspace, culprit: &BisectCulprit) {
    ui.add_space(10.0);
    let mut history = None;
    egui::Frame::default()
        .fill(PANEL)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Coupable trouvé")
                    .size(16.0)
                    .color(RED)
                    .strong(),
            );
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&culprit.short)
                        .size(18.0)
                        .color(BLUE)
                        .strong(),
                );
                ui.label(RichText::new(&culprit.subject).size(18.0).strong());
            });
            ui.label(
                RichText::new(format!(
                    "{} · {}",
                    culprit.author,
                    relative_time(culprit.timestamp)
                ))
                .color(DIM),
            );
            ui.add_space(8.0);
            ui.label("Les fichiers qu'il a modifiés (clic : voir ce qui a changé) :");
            for (change, path) in &culprit.files {
                let color = match change {
                    Change::Added => GREEN,
                    Change::Deleted => RED,
                    _ => YELLOW,
                };
                let text = RichText::new(format!("{}  {path}", change.symbol())).color(color);
                if ui.link(text).clicked() {
                    history = Some(path.clone());
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Ton dossier est revenu à ton point de départ.").color(DIM));
        });
    ui.add_space(8.0);
    if ui.button("Fermer").clicked() {
        ws.close_bisect();
    }
    if let Some(path) = history {
        ws.open_file_history_at(&path, Some(&culprit.commit));
    }
}
