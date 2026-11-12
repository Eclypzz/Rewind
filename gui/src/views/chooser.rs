//! L'écran d'accueil : choisir un dépôt.

use super::*;

/// Ce que l'utilisateur a demandé depuis l'écran d'accueil.
pub enum ChooserAction {
    None,
    Open(std::path::PathBuf),
    Sandbox,
}

pub fn chooser(ctx: &egui::Context, chooser: &mut Chooser) -> ChooserAction {
    let mut action = ChooserAction::None;
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(60.0);
            ui.label(RichText::new("rewind").size(42.0).strong().color(BLUE));
            ui.label(RichText::new("Ne plus jamais être perdu dans son projet Git.").color(DIM));
            ui.add_space(30.0);
            ui.label(RichText::new("Sur quel projet veux-tu travailler ?").size(18.0));
            ui.add_space(10.0);
            if let Some(error) = &chooser.error {
                ui.label(RichText::new(format!("⚠ {error}")).color(RED));
            }
            ui.add_space(10.0);

            ui.set_max_width(560.0);
            for path in &chooser.recents {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                let text = format!("{name}\n{}", path.display());
                if card_button(ui, &text, BLUE).clicked() {
                    action = ChooserAction::Open(path.clone());
                }
            }
            if card_button(
                ui,
                "★ Bac à sable\nun faux projet pour tout essayer sans risque",
                YELLOW,
            )
            .clicked()
            {
                action = ChooserAction::Sandbox;
            }

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut chooser.path)
                        .hint_text("… ou colle le chemin d'un dossier")
                        .desired_width(420.0),
                );
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Ouvrir").clicked() || entered {
                    let path = chooser.path.trim().trim_matches('"');
                    if !path.is_empty() {
                        action = ChooserAction::Open(path.into());
                    }
                }
            });
        });
    });
    action
}

/// Un grand bouton en forme de carte (sur toute la largeur).
fn card_button(ui: &mut egui::Ui, text: &str, accent: Color32) -> egui::Response {
    let button = egui::Button::new(RichText::new(text).size(15.0))
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, accent.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(ui.available_width(), 52.0));
    ui.add(button)
}
