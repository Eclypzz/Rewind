//! Le dessin de l'application : l'accueil, l'en-tête, les pages et les fenêtres.
//!
//! egui fonctionne en « mode immédiat » : à chaque image, on redécrit toute
//! l'interface à partir de l'état. Un bouton, c'est `if ui.button("…").clicked()` :
//! on dessine et on réagit au même endroit. Pas d'objets à garder synchronisés.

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

/// Ce que l'utilisateur a demandé depuis l'écran d'accueil.
pub enum ChooserAction {
    None,
    Open(std::path::PathBuf),
    Sandbox,
}

// ------------------------------------------------------------------ Accueil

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

// ------------------------------------------------------------- Dépôt ouvert

/// Dessine un dépôt ouvert. Renvoie vrai si l'utilisateur veut changer de dépôt.
pub fn workspace(ctx: &egui::Context, ws: &mut Workspace) -> bool {
    let mut change_repo = false;

    egui::TopBottomPanel::top("en-tete")
        .frame(egui::Frame::default().fill(PANEL).inner_margin(12.0))
        .show(ctx, |ui| change_repo = header(ui, ws));

    egui::TopBottomPanel::bottom("message")
        .frame(egui::Frame::default().fill(PANEL).inner_margin(8.0))
        .show(ctx, |ui| match &ws.notice {
            Some(notice) => {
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
        });

    egui::SidePanel::left("navigation")
        .resizable(false)
        .exact_width(170.0)
        .frame(egui::Frame::default().fill(PANEL).inner_margin(12.0))
        .show(ctx, |ui| navigation(ui, ws));

    egui::CentralPanel::default()
        .frame(egui::Frame::default().fill(BACKGROUND).inner_margin(16.0))
        .show(ctx, |ui| match ws.page {
            Page::Files => files_page(ui, ws),
            Page::Tree => tree_page(ui, ws),
            Page::Timeline => timeline_page(ui, ws),
            Page::Conflicts => conflicts_page(ui, ws),
            Page::FileHistory => file_history_page(ui, ws),
            Page::Bisect => bisect_page(ui, ws),
            Page::Assemble => assemble_page(ui, ws),
        });

    dialogs(ctx, ws);
    change_repo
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
        if ui.add(button).clicked() {
            ws.go_to(page);
        }
    }
}

// ------------------------------------------------------------------ Fichiers

fn files_page(ui: &mut egui::Ui, ws: &mut Workspace) {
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

fn text_format(color: Color32) -> egui::TextFormat {
    egui::TextFormat {
        font_id: FontId::proportional(14.0),
        color,
        ..Default::default()
    }
}

// -------------------------------------------------------------------- Arbre

/// Taille d'une bulle et espacement de la grille, en points.
const BUBBLE: Vec2 = Vec2::new(150.0, 36.0);
const COLUMN: f32 = 190.0;
const ROW: f32 = 58.0;

fn tree_page(ui: &mut egui::Ui, ws: &mut Workspace) {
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
        painter.rect_filled(rect, CornerRadius::same(radius), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(
                if selected { 3.0_f32 } else { 1.5 },
                if selected { YELLOW } else { border },
            ),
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

        let response = ui.interact(rect, ui.id().with(("bulle", &branch.name)), Sense::click());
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

// --------------------------------------------------------------- Chronologie

fn timeline_page(ui: &mut egui::Ui, ws: &mut Workspace) {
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

// ------------------------------------------------------------------ Conflits

/// La résolution d'une fusion : chaque fichier en conflit, ses deux versions côte
/// à côte, et un bouton par décision.
fn conflicts_page(ui: &mut egui::Ui, ws: &mut Workspace) {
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

// ------------------------------------------------- Versions d'un fichier

/// Nombre maximum de lignes de texte affichées (au-delà, l'affichage ralentirait).
const MAX_LINES: usize = 3_000;

/// À gauche, les fichiers suivis ; à droite, les versions du fichier choisi,
/// avec une barre de temps pour voyager de l'une à l'autre.
fn file_history_page(ui: &mut egui::Ui, ws: &mut Workspace) {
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

// ------------------------------------------------------------ Commit fautif

/// La recherche du commit qui a cassé quelque chose : choisir la dernière version
/// qui marchait, puis répondre « ça marche ? » à chaque version proposée (ou
/// laisser rewind tester tout seul), jusqu'au coupable.
fn bisect_page(ui: &mut egui::Ui, ws: &mut Workspace) {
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

// ---------------------------------------------------------------- Assembler

/// Ce que l'utilisateur a choisi dans une colonne de l'assemblage.
enum AssemblyPick {
    Branch(usize, String),
    Version(usize, usize),
}

/// Assembler « la fonctionnalité 1 à la version 2 » avec « la fonctionnalité 2 à la
/// version 3 », deux versions qui n'ont jamais coexisté, dans une branche d'essai.
fn assemble_page(ui: &mut egui::Ui, ws: &mut Workspace) {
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

// ------------------------------------------------------------------ Fenêtres

/// Les fenêtres de confirmation, centrées par-dessus la page.
fn dialogs(ctx: &egui::Context, ws: &mut Workspace) {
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
