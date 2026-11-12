//! La page Arbre : la carte du projet en bulles, et les actions sur une branche.

use super::*;

/// Taille d'une bulle et espacement de la grille, en points.
const BUBBLE: Vec2 = Vec2::new(150.0, 36.0);
const COLUMN: f32 = 190.0;
const ROW: f32 = 58.0;

pub(super) fn tree_page(ui: &mut egui::Ui, ws: &mut Workspace) {
    let details_width = 330.0;
    ui.horizontal_top(|ui| {
        // À gauche : la carte du projet.
        let map_width = (ui.available_width() - details_width - 16.0).max(200.0);
        ui.vertical(|ui| {
            ui.set_width(map_width);
            ui.label(RichText::new("Carte du projet").size(18.0).strong());
            ui.label(RichText::new("Clic : choisir · clic droit : actions").color(DIM));
            egui::ScrollArea::both()
                .id_salt("carte")
                .max_height(ui.available_height())
                .show(ui, |ui| tree_canvas(ui, ws));
        });
        // À droite : la branche choisie et ses versions.
        ui.vertical(|ui| {
            ui.set_width(details_width);
            branch_details(ui, ws);
        });
    });
}

/// Dessine les bulles et les liens courbes, et gère les clics.
fn tree_canvas(ui: &mut egui::Ui, ws: &mut Workspace) {
    let placed = layout(&ws.tree);
    let columns = placed.iter().map(|p| p.column).max().unwrap_or(0) + 1;
    let size = Vec2::new(
        columns as f32 * COLUMN + 40.0,
        placed.len() as f32 * ROW + 40.0,
    );
    let (canvas, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(canvas);
    let origin = canvas.min + Vec2::new(16.0, 16.0);
    let bubble_at = |column: usize, row: usize| {
        egui::Rect::from_min_size(
            origin + Vec2::new(column as f32 * COLUMN, row as f32 * ROW),
            BUBBLE,
        )
    };

    // 1. Les liens, sous les bulles : une courbe du bord droit du parent
    //    au bord gauche de l'enfant.
    for item in &placed {
        let Some(parent) = item.parent else { continue };
        let from = bubble_at(placed[parent].column, placed[parent].row).right_center();
        let to = bubble_at(item.column, item.row).left_center();
        let bend = (to.x - from.x) * 0.5;
        let curve = CubicBezierShape::from_points_stroke(
            [
                from,
                Pos2::new(from.x + bend, from.y),
                Pos2::new(to.x - bend, to.y),
                to,
            ],
            false,
            Color32::TRANSPARENT,
            Stroke::new(2.0_f32, SURFACE_HOVER),
        );
        painter.add(curve);
    }

    // 2. Les bulles.
    let mut action: Option<(String, &'static str)> = None;
    for item in &placed {
        let node = &ws.tree[item.index];
        let branch = &node.branch;
        let rect = bubble_at(item.column, item.row);
        let ghost = node.archived.is_some();
        let selected = ws.selected_branch.as_deref() == Some(branch.name.as_str());

        // On demande d'abord la réaction à la souris, pour dessiner la bulle selon
        // qu'elle est survolée : elle grossit un peu et s'éclaircit, en douceur.
        let id = ui.id().with(("bulle", &branch.name));
        let response = ui.interact(rect, id, Sense::click());
        let hover = motion::toggle(ui.ctx(), id.with("survol"), response.hovered());
        let chosen = motion::toggle(ui.ctx(), id.with("choisie"), selected);
        let rect = rect.expand(3.0 * hover);

        let (fill, border, text_color) = if ghost {
            (BACKGROUND, SURFACE_HOVER, DIM)
        } else if branch.is_current {
            (GREEN.gamma_multiply(0.18), GREEN, TEXT)
        } else if branch.merged_into.is_some() {
            (SURFACE, MAUVE.gamma_multiply(0.6), TEXT)
        } else {
            (SURFACE, BLUE.gamma_multiply(0.6), TEXT)
        };
        // La racine est un rectangle (le « projet »), les autres des bulles arrondies.
        let radius = if node.depth == 0 { 6 } else { 18 };
        // `lerp_to_gamma` : un mélange de deux couleurs, de 0 (la première) à 1 (la seconde).
        let fill = fill.lerp_to_gamma(SURFACE_HOVER, 0.5 * hover);
        painter.rect_filled(rect, CornerRadius::same(radius), fill);
        // La sélection : la bordure s'épaissit et passe au jaune progressivement.
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(1.5 + 1.5 * chosen, border.lerp_to_gamma(YELLOW, chosen)),
            egui::StrokeKind::Inside,
        );
        let label = if ghost {
            format!("✝ {}", branch.name)
        } else {
            branch.name.clone()
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(15.0),
            text_color,
        );
        // Petite pastille sous la bulle : actuelle, fusionnée, supprimée.
        let tag = if ghost {
            Some(("supprimée", DIM))
        } else if branch.is_current {
            Some(("actuelle", GREEN))
        } else if branch.merged_into.is_some() {
            Some(("fusionnée", MAUVE))
        } else {
            None
        };
        if let Some((tag, color)) = tag {
            painter.text(
                rect.center_bottom() + Vec2::new(0.0, 9.0),
                Align2::CENTER_CENTER,
                tag,
                FontId::proportional(11.0),
                color,
            );
        }

        if response.clicked() {
            action = Some((branch.name.clone(), "choisir"));
        }
        response.context_menu(|ui| {
            if let Some(chosen) = branch_menu(ui, branch.is_current, ghost) {
                action = Some((branch.name.clone(), chosen));
                ui.close_menu();
            }
        });
    }

    if let Some((name, what)) = action {
        run_branch_action(ws, &name, what);
    }
}

/// Le menu d'une branche ; renvoie l'action choisie.
fn branch_menu(ui: &mut egui::Ui, is_current: bool, ghost: bool) -> Option<&'static str> {
    let mut chosen = None;
    if ghost {
        if ui.button("🔀 Recréer cette branche").clicked() {
            chosen = Some("recreer");
        }
        return chosen;
    }
    if !is_current && ui.button("🔀 Aller sur cette branche").clicked() {
        chosen = Some("aller");
    }
    if ui.button("+ Créer une branche depuis celle-ci").clicked() {
        chosen = Some("creer");
    }
    if ui.button("★ Assembler avec une autre branche…").clicked() {
        chosen = Some("assembler");
    }
    if !is_current {
        if ui.button("⤵ Fusionner dans la branche actuelle…").clicked() {
            chosen = Some("fusionner");
        }
        if ui
            .button("⬆ Rebaser la branche actuelle dessus…")
            .on_hover_text("Rejoue tes commits par-dessus le dernier commit de cette branche")
            .clicked()
        {
            chosen = Some("rebaser");
        }
        if ui.button("🗑 Supprimer (annulable)").clicked() {
            chosen = Some("supprimer");
        }
    }
    chosen
}

fn run_branch_action(ws: &mut Workspace, name: &str, what: &str) {
    match what {
        "choisir" => ws.select_branch(name),
        "aller" => ws.switch_branch(name),
        "creer" => {
            ws.dialog = Some(Dialog::CreateBranch {
                from: name.to_string(),
                name: String::new(),
            })
        }
        "fusionner" => ws.ask_merge(name),
        "rebaser" => ws.ask_rebase(name),
        "assembler" => ws.start_assembly(name),
        "supprimer" => {
            ws.dialog = Some(Dialog::ConfirmDelete {
                branch: name.to_string(),
            })
        }
        "recreer" => ws.restore_archived(name),
        _ => {}
    }
}

/// Le panneau de droite : la branche choisie, ses actions et ses versions.
fn branch_details(ui: &mut egui::Ui, ws: &mut Workspace) {
    let Some(node) = ws.selected_node().cloned() else {
        ui.label(RichText::new("Choisis une branche sur la carte.").color(DIM));
        return;
    };
    let branch = &node.branch;
    egui::Frame::default()
        .fill(PANEL)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&branch.name).size(20.0).strong());
            if let Some(ghost) = &node.archived {
                let status = if ghost.merged {
                    "fusionnée"
                } else {
                    "abandonnée"
                };
                ui.label(RichText::new(format!("Supprimée · {status}")).color(DIM));
                ui.label(format!("Dernier commit : {}", ghost.subject));
                if ui.button("🔀 Recréer cette branche").clicked() {
                    run_branch_action(ws, &branch.name, "recreer");
                }
                return;
            }
            if branch.is_current {
                ui.label(RichText::new("● branche actuelle").color(GREEN));
            }
            if let Some(parent) = &branch.merged_into {
                ui.label(RichText::new(format!("✔ fusionnée dans {parent}")).color(MAUVE));
            }
            ui.label(RichText::new(format!("Dernier commit : {}", branch.subject)).color(DIM));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if !branch.is_current && ui.button("🔀 Aller dessus").clicked() {
                    run_branch_action(ws, &branch.name, "aller");
                }
                if ui.button("+ Nouvelle branche").clicked() {
                    run_branch_action(ws, &branch.name, "creer");
                }
                if !branch.is_current && ui.button("⤵ Fusionner").clicked() {
                    run_branch_action(ws, &branch.name, "fusionner");
                }
                if !branch.is_current && ui.button("⬆ Rebaser dessus").clicked() {
                    run_branch_action(ws, &branch.name, "rebaser");
                }
                if ui.button("★ Assembler").clicked() {
                    run_branch_action(ws, &branch.name, "assembler");
                }
            });
        });

    ui.add_space(10.0);
    ui.label(RichText::new(format!("Versions ({})", ws.versions.len())).strong());
    egui::ScrollArea::vertical()
        .id_salt("versions")
        .show(ui, |ui| {
            for version in ws.versions.iter().rev() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("v{}", version.number))
                            .color(BLUE)
                            .strong(),
                    );
                    ui.label(&version.subject);
                });
                ui.label(
                    RichText::new(format!(
                        "      {} · {} · {}",
                        version.short,
                        version.author,
                        relative_time(version.timestamp)
                    ))
                    .small()
                    .color(DIM),
                );
            }
        });
}
