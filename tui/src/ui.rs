//! Dessin de l'interface (le HUD).

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use rewind_core::{
    BisectStep, BranchNode, Change, DiffLineKind, FileEntry, FileVersion, MergeKind, MergePreview,
    PushPreview, RebasePreview, RepoStatus, RestorePreview, RevertPreview, TRASH_DAYS,
};

use crate::app::{
    unix_now, App, AssembleStage, AssemblyDraft, ClickAction, Clickable, Flash, InputKind,
    MenuItem, Mode, Panel, TimelineTab, View, HISTORY_MENU, SAVE_MENU, TRASH_MENU,
};

/// En dessous de cette largeur, les panneaux s'empilent verticalement.
const NARROW_WIDTH: u16 = 90;

pub fn draw(frame: &mut Frame, app: &App) {
    // Les zones cliquables sont refaites à chaque dessin : elles suivent toujours
    // ce qui est réellement affiché, même si la fenêtre change de taille.
    app.clickables.borrow_mut().clear();
    draw_screen(frame, app);
    // En dernier : tout ce qui ressemble à une touche (« o », « u »…) devient un bouton.
    register_key_buttons(frame.buffer_mut(), app);
}

fn draw_screen(frame: &mut Frame, app: &App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(5),
        Constraint::Min(5),
        // Message du moment + raccourcis sur deux lignes si l'écran est étroit.
        Constraint::Length(3),
    ])
    .areas(frame.area());

    draw_header(frame, header, app);

    match (app.view, &app.status) {
        (View::Timeline, _) => draw_timeline(frame, body, app),
        (View::Tree, _) => draw_tree(frame, body, app),
        (View::Bisect, _) => draw_bisect(frame, body, app),
        (View::Conflicts, _) => draw_conflicts(frame, body, app),
        (View::FileHistory, _) => draw_file_history(frame, body, app),
        (View::Files, Some(status)) if status.is_clean() => draw_clean(frame, body),
        (View::Files, Some(_)) => draw_files(frame, body, app),
        (View::Files, None) => frame.render_widget(
            Paragraph::new("Lecture du dépôt…").block(Block::bordered()),
            body,
        ),
    }

    draw_footer(frame, footer, app);

    // Les fenêtres surgissantes sont dessinées en dernier, par-dessus le reste.
    match &app.mode {
        Mode::Normal => {}
        Mode::Input { kind, text } => draw_input_popup(frame, kind, text),
        Mode::BranchMenu {
            branch,
            items,
            selected,
        } => draw_branch_menu(frame, app, branch, items, *selected),
        Mode::ConfirmUndo { description } => draw_undo_popup(frame, description),
        Mode::ConfirmRewind {
            entry,
            steps,
            preview,
        } => draw_rewind_popup(
            frame,
            "Revenir à l'état juste avant :",
            &entry.description,
            Some(*steps),
            preview,
        ),
        Mode::ConfirmDelete { branch } => draw_delete_popup(frame, branch),
        Mode::ConfirmPush { preview } => draw_push_popup(frame, preview),
        Mode::HistoryMenu { entry, selected } => draw_choice(
            frame,
            app,
            &format!("{} — {}", entry.short, entry.description),
            &HISTORY_MENU,
            *selected,
        ),
        Mode::ConfirmReset { entry, preview } => draw_rewind_popup(
            frame,
            "Ramener la branche actuelle sur ce commit :",
            &format!("{} — {}", entry.short, entry.description),
            None,
            preview,
        ),
        Mode::SaveMenu { save, selected } => draw_choice(
            frame,
            app,
            &format!("Sauvegarde auto {} — {}", save.short, save.branch),
            &SAVE_MENU,
            *selected,
        ),
        Mode::PickFile {
            save,
            files,
            selected,
        } => draw_choice(
            frame,
            app,
            &format!("Quel fichier restaurer depuis {} ?", save.short),
            files,
            *selected,
        ),
        Mode::ConfirmShadow { save, preview } => draw_rewind_popup(
            frame,
            "Remettre les fichiers comme dans la sauvegarde auto :",
            &format!(
                "{} — {} ({})",
                save.short,
                relative_time(unix_now(), save.timestamp),
                save.branch
            ),
            None,
            preview,
        ),
        Mode::TrashMenu { entry, selected } => draw_choice(
            frame,
            app,
            &format!("Ombre de {}", entry.branch),
            &TRASH_MENU,
            *selected,
        ),
        Mode::ConfirmMerge { preview } => draw_merge_popup(frame, preview),
        Mode::ConfirmAbortMerge => draw_abort_merge_popup(frame),
        Mode::AssemblePick {
            stage,
            draft,
            options,
            selected,
        } => {
            let title = match stage {
                AssembleStage::FirstVersion => {
                    format!("Assembler : quelle version de {} ?", draft.first_branch)
                }
                AssembleStage::SecondBranch => "Avec quelle autre branche ?".to_string(),
                AssembleStage::SecondVersion => format!(
                    "Quelle version de {} ?",
                    draft.second_branch.as_deref().unwrap_or("?")
                ),
            };
            let labels: Vec<&str> = options.iter().map(|o| o.display.as_str()).collect();
            draw_choice(frame, app, &title, &labels, *selected)
        }
        Mode::ConfirmAssembly {
            draft,
            name,
            preview,
        } => draw_assembly_popup(frame, draft, name, preview),
        Mode::ConfirmRebase { preview } => draw_rebase_popup(frame, preview),
        Mode::ConfirmRevert { preview, .. } => draw_revert_popup(frame, preview),
        Mode::ConfirmFileRestore { path, version } => draw_file_restore_popup(frame, path, version),
        Mode::PickGood { versions, selected } => {
            let now = unix_now();
            let labels: Vec<String> = versions
                .iter()
                .map(|v| {
                    format!(
                        "{}  {}  ({})",
                        v.short,
                        v.subject,
                        relative_time(now, v.timestamp)
                    )
                })
                .collect();
            draw_choice(
                frame,
                app,
                "Quelle est la dernière version qui marchait ?",
                &labels,
                *selected,
            )
        }
    }
}

/// Aperçu avant un rebase.
/// Annuler retirerait des commits déjà envoyés : on explique pourquoi c'est refusé,
/// et on propose de les défaire par un commit inverse.
fn draw_revert_popup(frame: &mut Frame, preview: &RevertPreview) {
    let count = preview.commits.len();
    let mut text = vec![Line::from(
        format!(
            "Déjà envoyé sur le dépôt distant ({count} commit{}) :",
            plural(count)
        )
        .bold(),
    )];
    for (short, subject) in preview.commits.iter().take(MERGE_MAX_LINES) {
        text.push(Line::from(vec![
            format!("  {short}  ").yellow(),
            Span::raw(subject.clone()),
        ]));
    }
    text.extend([
        Line::default(),
        Line::from("Le retirer ici ne le retirerait pas de là-bas, et ta branche divergerait."),
        Line::from("Proposition : le défaire par un nouveau commit inverse (revert).".bold()),
        Line::from(format!("Fichiers concernés : {}", preview.files.join(", ")).dark_gray()),
        Line::from("Il suffira ensuite de l'envoyer. Annulable avec u.".dark_gray()),
        Line::from(vec![
            " o ".black().on_gray(),
            " défaire par un commit inverse   ".into(),
            " n ".black().on_gray(),
            " non".into(),
        ]),
    ]);
    let area = popup_area(frame.area(), 80, text.len() as u16 + 2);
    let block = Block::bordered()
        .title(" Commit déjà envoyé ".bold())
        .border_style(Style::new().fg(Color::Yellow));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        area,
    );
}

fn draw_rebase_popup(frame: &mut Frame, preview: &RebasePreview) {
    let count = preview.commits.len();
    let mut text = vec![
        Line::from(vec![
            Span::raw("Rejouer les commits de "),
            preview.branch.clone().bold(),
            Span::raw(" par-dessus "),
            preview.onto.clone().cyan().bold(),
            Span::raw(" ?"),
        ]),
        Line::from("L'historique reste droit, sans commit de fusion.".dark_gray()),
        Line::default(),
        Line::from(format!("{count} commit{} rejoué{} :", plural(count), plural(count)).bold()),
    ];
    for subject in preview.commits.iter().take(MERGE_MAX_LINES) {
        text.push(Line::from(vec!["  ↷ ".cyan(), Span::raw(subject.clone())]));
    }
    if count > MERGE_MAX_LINES {
        text.push(Line::from(
            format!("  … et {} autre(s)", count - MERGE_MAX_LINES).dark_gray(),
        ));
    }
    text.push(Line::default());
    if !preview.likely_conflicts.is_empty() {
        text.push(Line::from(
            format!(
                "⚠ Conflit probable dans {} : le rebase sera refusé, sans rien toucher.",
                preview.likely_conflicts.join(", ")
            )
            .red(),
        ));
        text.push(Line::from(
            "  Une fusion, dont rewind sait résoudre les conflits, est plus adaptée.".dark_gray(),
        ));
    }
    if preview.already_pushed {
        text.push(Line::from(
            "⚠ Certains de ces commits ont déjà été envoyés : après le rebase, l'envoi".yellow(),
        ));
        text.push(Line::from(
            "  sera refusé (les commits sont réécrits). Préfère une fusion.".yellow(),
        ));
    }
    text.extend([
        Line::from("Annulable avec u : les commits d'origine reviennent.".dark_gray()),
        Line::from(vec![
            " o ".black().on_gray(),
            " rebaser   ".into(),
            " n ".black().on_gray(),
            " non".into(),
        ]),
    ]);
    let area = popup_area(frame.area(), 76, text.len() as u16 + 2);
    let block = Block::bordered()
        .title(" Rebaser ? ".bold())
        .border_style(Style::new().fg(Color::Cyan));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        area,
    );
}

/// Aperçu avant un assemblage de versions.
fn draw_assembly_popup(
    frame: &mut Frame,
    draft: &AssemblyDraft,
    name: &str,
    preview: &MergePreview,
) {
    let first = draft.first.as_ref().map_or("?", |(_, l)| l.as_str());
    let second = draft.second.as_ref().map_or("?", |(_, l)| l.as_str());
    let mut text = vec![
        Line::from(vec![
            Span::raw("Créer la branche d'essai "),
            name.to_string().cyan().bold(),
            Span::raw(" :"),
        ]),
        Line::from(vec![
            "  ● ".cyan(),
            first.to_string().bold(),
            "  point de départ".dark_gray(),
        ]),
        Line::from(vec![
            "  + ".cyan(),
            second.to_string().bold(),
            "  fusionnée dedans".dark_gray(),
        ]),
        Line::from(
            format!(
                "Les branches {} et {} ne sont pas touchées.",
                draft.first_branch,
                draft.second_branch.as_deref().unwrap_or("?")
            )
            .dark_gray(),
        ),
        Line::default(),
        Line::from(format!(
            "{} fichier(s) apporté(s) par {second}.",
            preview.changes.len()
        )),
    ];
    if preview.whitespace_resolved {
        text.push(Line::from(
            "Des conflits d'espaces seulement seront réglés automatiquement.".cyan(),
        ));
    }
    if preview.conflicts.is_empty() {
        text.push(Line::from("✓ Aucun conflit.".green()));
    } else {
        text.push(Line::from(
            format!(
                "⚠ {} conflit(s) : {} — tu pourras les résoudre ensuite.",
                preview.conflicts.len(),
                preview.conflicts.join(", ")
            )
            .red(),
        ));
    }
    text.extend([
        Line::default(),
        Line::from("Pense à lancer tes tests sur la branche d'essai : deux versions".dark_gray()),
        Line::from(
            "qui n'ont jamais coexisté peuvent se combiner sans conflit… et casser.".dark_gray(),
        ),
        Line::from("Annulable d'un coup avec u.".dark_gray()),
        Line::from(vec![
            " o ".black().on_gray(),
            " assembler   ".into(),
            " n ".black().on_gray(),
            " non".into(),
        ]),
    ]);
    let area = popup_area(frame.area(), 76, text.len() as u16 + 2);
    let block = Block::bordered()
        .title(" Assembler des versions ? ".bold())
        .border_style(Style::new().fg(Color::Cyan));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        area,
    );
}

/// Historique d'un fichier : la barre de temps en haut, les versions à gauche,
/// ce que la version choisie a changé à droite.
fn draw_file_history(frame: &mut Frame, area: Rect, app: &App) {
    let path = app.history_path.as_deref().unwrap_or("?");
    let [bar_area, rest] =
        Layout::vertical([Constraint::Length(4), Constraint::Min(3)]).areas(area);
    let [list_area, diff_area] = if area.width < NARROW_WIDTH {
        Layout::vertical([Constraint::Percentage(35), Constraint::Percentage(65)]).areas(rest)
    } else {
        Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)]).areas(rest)
    };
    let now = unix_now();
    let count = app.file_versions.len();
    let selected = app.version_selected.min(count.saturating_sub(1));

    // La barre de temps : un point par version, la version choisie en surbrillance.
    // Si elles ne tiennent pas toutes, on montre une fenêtre autour de la version choisie.
    let bar_block = Block::bordered()
        .title(format!(" Historique de {path} ").bold())
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(Color::Yellow));
    let fits = (bar_area.width.saturating_sub(6) / 3).max(1) as usize;
    let start = selected
        .saturating_sub(fits / 2)
        .min(count.saturating_sub(fits));
    let mut bar = vec![if start > 0 {
        "… ".dark_gray()
    } else {
        "  ".into()
    }];
    for i in start..count.min(start + fits) {
        if i > start {
            bar.push("──".dark_gray());
        }
        bar.push(if i == selected {
            "◉".yellow().bold()
        } else if Some(i) == app.compare_base {
            // La version de référence d'une comparaison.
            "◆".cyan().bold()
        } else {
            "●".dark_gray()
        });
    }
    if start + fits < count {
        bar.push(" …".dark_gray());
    }
    let info = match app.file_versions.get(selected) {
        Some(v) => Line::from(vec![
            format!("  Version {} / {count}", v.number).yellow().bold(),
            format!("  {}  « {} »", v.short, v.subject).into(),
            format!("  · {}, {}", v.author, relative_time(now, v.timestamp)).dark_gray(),
        ]),
        None => Line::from("  Aucune version."),
    };
    frame.render_widget(
        Paragraph::new(vec![Line::from(bar), info]).block(bar_block),
        bar_area,
    );

    // Les versions, de la plus ancienne à la plus récente.
    let items: Vec<ListItem> = app
        .file_versions
        .iter()
        .map(|v| {
            let mut spans = vec![
                format!("{:>3}  ", v.number).yellow(),
                Span::raw(v.subject.clone()),
            ];
            if v.path != path {
                spans.push(format!("  ({})", v.path).dark_gray());
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let list = List::new(items)
        .block(Block::bordered().title(format!(" Versions ({count}) ").bold()))
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(list, list_area, &mut state);
    register_rows(
        app,
        inner(list_area),
        count,
        Some(selected),
        ClickAction::ListRow,
    );

    // Ce que la version choisie a changé.
    let lines: Vec<Line> = app
        .version_diff
        .iter()
        .map(|line| match line.kind {
            DiffLineKind::Hunk => Line::from(line.text.clone().cyan()),
            DiffLineKind::Added => Line::from(format!("+ {}", line.text).green()),
            DiffLineKind::Removed => Line::from(format!("- {}", line.text).red()),
            DiffLineKind::Context => Line::from(format!("  {}", line.text).dark_gray()),
        })
        .collect();
    let base = app
        .compare_base
        .and_then(|b| app.file_versions.get(b))
        .filter(|b| Some(b.number) != app.file_versions.get(selected).map(|v| v.number));
    let title = match (base, app.file_versions.get(selected)) {
        (Some(b), Some(v)) => format!(" De la version {} à la version {} ", b.number, v.number),
        (None, Some(v)) => format!(" Ce que la version {} a changé ", v.number),
        _ => " Changements ".to_string(),
    };
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title(title.bold())),
        diff_area,
    );
}

fn draw_file_restore_popup(frame: &mut Frame, path: &str, version: &FileVersion) {
    let area = popup_area(frame.area(), 70, 8);
    let block = Block::bordered()
        .title(" Revenir à cette version ? ".bold())
        .border_style(Style::new().fg(Color::Yellow));
    let text = vec![
        Line::from(vec![
            Span::raw("Remettre "),
            path.to_string().bold(),
            Span::raw(format!(" comme à la version {} :", version.number)),
        ]),
        Line::from(format!("  {}  « {} »", version.short, version.subject).yellow()),
        Line::from("Seul ce fichier change. Annulable avec u.".dark_gray()),
        Line::default(),
        Line::from(vec![
            " o ".black().on_gray(),
            " oui   ".into(),
            " n ".black().on_gray(),
            " non".into(),
        ]),
    ];
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(text).block(block), area);
}

/// Vue de résolution des conflits : les fichiers à gauche, l'explication à droite.
fn draw_conflicts(frame: &mut Frame, area: Rect, app: &App) {
    let Some(merge) = &app.merge else {
        frame.render_widget(Paragraph::new("Aucune fusion en cours."), area);
        return;
    };
    let [files_area, detail_area] = if area.width < NARROW_WIDTH {
        Layout::vertical([Constraint::Percentage(35), Constraint::Percentage(65)]).areas(area)
    } else {
        Layout::horizontal([Constraint::Percentage(35), Constraint::Percentage(65)]).areas(area)
    };

    // À gauche : les fichiers en conflit, puis ceux déjà résolus.
    let left = merge.conflicts.len();
    // Titre court : la colonne est étroite. Le détail de la fusion est à droite.
    let title = format!(" {left} conflit{} à résoudre ", plural(left));
    let mut items: Vec<ListItem> = merge
        .conflicts
        .iter()
        .map(|c| ListItem::new(Line::from(vec!["⚠ ".red(), Span::raw(c.path.clone())])))
        .collect();
    items.extend(
        merge
            .resolved
            .iter()
            .map(|path| ListItem::new(Line::from(vec!["✓ ".green(), path.clone().dark_gray()]))),
    );
    let block = Block::bordered()
        .title(title.bold())
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(Color::Red));
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    let selected = (left > 0).then_some(app.conflict_selected);
    let mut state = ListState::default().with_selected(selected);
    frame.render_stateful_widget(list, files_area, &mut state);
    register_rows(app, inner(files_area), left, selected, ClickAction::ListRow);

    // À droite : les deux versions de chaque conflit du fichier choisi.
    let key = |k: &str| format!(" {k} ").black().on_gray();
    let (title, text) = match merge.conflicts.get(app.conflict_selected) {
        None => (
            " Tout est résolu ".to_string(),
            vec![
                Line::from("✓ Tous les conflits sont résolus.".green().bold()),
                Line::default(),
                Line::from(vec![key("t"), " terminer la fusion".into()]),
            ],
        ),
        Some(file) => {
            let mut lines = vec![
                Line::from(format!("Fusion de {} dans {}", merge.source, merge.target).dark_gray()),
                Line::default(),
            ];
            if file.hunks.is_empty() {
                lines.push(Line::from(
                    "Ce fichier a été supprimé d'un côté et modifié de l'autre.",
                ));
            }
            for (i, hunk) in file.hunks.iter().enumerate() {
                lines.push(Line::from(format!("Conflit {} :", i + 1).bold()));
                lines.push(Line::from(
                    format!("  Ta version ({}) :", merge.target).green(),
                ));
                for line in &hunk.ours {
                    lines.push(Line::from(vec!["  │ ".green(), Span::raw(line.clone())]));
                }
                lines.push(Line::from(
                    format!("  Leur version ({}) :", merge.source).magenta(),
                ));
                for line in &hunk.theirs {
                    lines.push(Line::from(vec!["  │ ".magenta(), Span::raw(line.clone())]));
                }
                lines.push(Line::default());
            }
            lines.extend([
                Line::from(vec![
                    key("m"),
                    " garder ma version   ".into(),
                    key("l"),
                    " garder la leur".into(),
                ]),
                Line::from(vec![
                    key("e"),
                    " je l'ai corrigé moi-même dans mon éditeur".into(),
                ]),
            ]);
            let count = file.hunks.len();
            (
                format!(" {} : {count} conflit{} ", file.path, plural(count)),
                lines,
            )
        }
    };
    let block = Block::bordered()
        .title(title.bold())
        .border_style(Style::new().fg(Color::Red));
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        detail_area,
    );
}

fn draw_abort_merge_popup(frame: &mut Frame) {
    let area = popup_area(frame.area(), 64, 7);
    let block = Block::bordered()
        .title(" Abandonner la fusion ? ".bold())
        .border_style(Style::new().fg(Color::Yellow));
    let text = vec![
        Line::from("Tout revient exactement comme avant de lancer la fusion,"),
        Line::from("y compris les conflits déjà résolus."),
        Line::default(),
        Line::from(vec![
            " o ".black().on_gray(),
            " abandonner   ".into(),
            " n ".black().on_gray(),
            " continuer à résoudre".into(),
        ]),
    ];
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(text).block(block), area);
}

/// Nombre maximum de lignes par liste dans l'aperçu d'une fusion.
const MERGE_MAX_LINES: usize = 6;

/// Aperçu avant une fusion : commits apportés, fichiers modifiés, conflits.
fn draw_merge_popup(frame: &mut Frame, preview: &MergePreview) {
    let mut text = vec![
        Line::from(vec![
            Span::raw("Fusionner "),
            preview.source.clone().bold(),
            Span::raw(" dans "),
            preview.target.clone().green().bold(),
            Span::raw(" ?"),
        ]),
        Line::from(
            match preview.kind {
                MergeKind::FastForward => {
                    "Avance rapide : la branche avance simplement, sans commit de fusion."
                }
                _ if !preview.conflicts.is_empty() => "Les deux branches ont avancé.",
                _ => "Les deux branches ont avancé : un commit de fusion sera créé.",
            }
            .dark_gray(),
        ),
        Line::default(),
    ];

    let count = preview.commits.len();
    text.push(Line::from(
        format!("{count} commit{} apporté{} :", plural(count), plural(count)).bold(),
    ));
    for subject in preview.commits.iter().rev().take(MERGE_MAX_LINES) {
        text.push(Line::from(vec!["  + ".green(), Span::raw(subject.clone())]));
    }
    if count > MERGE_MAX_LINES {
        text.push(Line::from(
            format!("  … et {} autre(s)", count - MERGE_MAX_LINES).dark_gray(),
        ));
    }

    let files = preview.changes.len();
    text.push(Line::from(
        format!(
            "{files} fichier{} modifié{} :",
            plural(files),
            plural(files)
        )
        .bold(),
    ));
    for (change, path) in preview.changes.iter().take(MERGE_MAX_LINES) {
        let color = match change {
            Change::Added => Color::Green,
            Change::Deleted => Color::Red,
            _ => Color::Yellow,
        };
        text.push(Line::from(vec![
            Span::styled(format!("  {} ", change.symbol()), Style::new().fg(color)),
            Span::raw(path.clone()),
        ]));
    }
    if files > MERGE_MAX_LINES {
        text.push(Line::from(
            format!("  … et {} autre(s)", files - MERGE_MAX_LINES).dark_gray(),
        ));
    }

    if preview.whitespace_resolved {
        text.push(Line::default());
        text.push(Line::from(
            "Des conflits d'espaces seulement ont été réglés automatiquement.".cyan(),
        ));
    }

    text.push(Line::default());
    if preview.conflicts.is_empty() {
        text.extend([
            Line::from("Annulable avec u. Pense à lancer tes tests après la fusion :".dark_gray()),
            Line::from("une fusion sans conflit peut quand même casser le code.".dark_gray()),
            Line::from(vec![
                " o ".black().on_gray(),
                " fusionner   ".into(),
                " n ".black().on_gray(),
                " non".into(),
            ]),
        ]);
    } else {
        text.push(Line::from(
            format!(
                "⚠ {} conflit{} : les deux branches ont modifié les mêmes lignes.",
                preview.conflicts.len(),
                plural(preview.conflicts.len())
            )
            .red()
            .bold(),
        ));
        for path in preview.conflicts.iter().take(MERGE_MAX_LINES) {
            text.push(Line::from(format!("  ⚠ {path}").red()));
        }
        text.extend([
            Line::from("Tu pourras les résoudre un par un, ou abandonner : tout".dark_gray()),
            Line::from("reviendra alors exactement comme avant.".dark_gray()),
            Line::from(vec![
                " o ".black().on_gray(),
                " fusionner et résoudre les conflits   ".into(),
                " n ".black().on_gray(),
                " non".into(),
            ]),
        ]);
    }

    let area = popup_area(frame.area(), 74, text.len() as u16 + 2);
    let block = Block::bordered()
        .title(" Fusionner ? ".bold())
        .border_style(Style::new().fg(if preview.conflicts.is_empty() {
            Color::Cyan
        } else {
            Color::Red
        }));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        area,
    );
}

/// Vue de la recherche du commit fautif : la version à tester, ou le coupable.
fn draw_bisect(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered()
        .title(" Recherche du commit qui a cassé quelque chose ".bold())
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(Color::Yellow));
    let now = unix_now();
    let key = |k: &str| format!(" {k} ").black().on_gray();

    let text = match &app.bisect {
        Some(BisectStep::Testing {
            commit,
            remaining,
            steps_left,
        }) => vec![
            Line::from("Ton dossier montre maintenant cette version :"),
            Line::from(vec![
                format!("  {}  ", commit.short).yellow().bold(),
                format!("« {} »", commit.subject).bold(),
            ]),
            Line::from(
                format!(
                    "  par {}, {}",
                    commit.author,
                    relative_time(now, commit.timestamp)
                )
                .dark_gray(),
            ),
            Line::default(),
            Line::from(
                "Lance ton projet et vérifie : est-ce que ça marche ?"
                    .yellow()
                    .bold(),
            ),
            Line::default(),
            Line::from(vec![
                key("o"),
                " oui, ça marche    ".into(),
                key("n"),
                " non, c'est cassé".into(),
            ]),
            Line::from(vec![
                key("a"),
                " automatique : rewind lance une commande de test (ex. cargo test) à chaque étape"
                    .into(),
            ]),
            Line::from(vec![
                key("Échap"),
                " abandonner et revenir à ton point de départ".into(),
            ]),
            Line::default(),
            Line::from(
                format!(
                    "{remaining} commit{} suspect{} · encore {steps_left} essai{} au plus",
                    plural(*remaining),
                    plural(*remaining),
                    plural(*steps_left)
                )
                .dark_gray(),
            ),
        ],
        Some(BisectStep::Found(culprit)) => {
            let mut lines = vec![
                Line::from("Trouvé ! Le problème vient de ce commit :".green().bold()),
                Line::from(vec![
                    format!("  {}  ", culprit.short).yellow().bold(),
                    format!("« {} »", culprit.subject).bold(),
                ]),
                Line::from(
                    format!(
                        "  par {}, {}",
                        culprit.author,
                        relative_time(now, culprit.timestamp)
                    )
                    .dark_gray(),
                ),
                Line::default(),
                Line::from(format!(
                    "Fichiers modifiés par ce commit ({}) :",
                    culprit.files.len()
                )),
            ];
            for (change, path) in culprit.files.iter().take(12) {
                let color = match change {
                    Change::Added => Color::Green,
                    Change::Deleted => Color::Red,
                    _ => Color::Yellow,
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("  {} ", change.symbol()), Style::new().fg(color)),
                    Span::raw(path.clone()),
                ]));
            }
            if culprit.files.len() > 12 {
                lines.push(Line::from(
                    format!("  … et {} autre(s)", culprit.files.len() - 12).dark_gray(),
                ));
            }
            lines.extend([
                Line::default(),
                Line::from(
                    "Tu es revenu à ton point de départ : rien n'a été modifié.".dark_gray(),
                ),
                Line::from(vec![key("Entrée"), " fermer".into()]),
            ]);
            lines
        }
        None => vec![Line::from("Aucune recherche en cours.")],
    };
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        area,
    );
}

/// Petite fenêtre de choix au centre de l'écran.
fn draw_choice<S: AsRef<str>>(
    frame: &mut Frame,
    app: &App,
    title: &str,
    options: &[S],
    selected: usize,
) {
    let width = options
        .iter()
        .map(|o| o.as_ref().chars().count())
        .chain([title.chars().count()])
        .max()
        .unwrap_or(20) as u16
        + 8;
    let area = popup_area(frame.area(), width, options.len() as u16 + 2);
    let block = Block::bordered()
        .title(format!(" {title} ").bold())
        .border_style(Style::new().fg(Color::Magenta));
    let list = List::new(
        options
            .iter()
            .map(|o| ListItem::new(o.as_ref().to_string())),
    )
    .block(block)
    .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
    .highlight_symbol("▶ ");
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_widget(Clear, area);
    frame.render_stateful_widget(list, area, &mut state);
    register_rows(
        app,
        inner(area),
        options.len(),
        Some(selected),
        ClickAction::MenuRow,
    );
}

/// Onglet « Sauvegardes » : l'ombre de la branche actuelle.
fn draw_saves(frame: &mut Frame, area: Rect, app: &App, block: Block) {
    if app.saves.is_empty() {
        let text = vec![
            Line::default(),
            Line::from("Aucune sauvegarde automatique pour cette branche.").centered(),
            Line::from(
                "Toutes les 30 s, rewind sauvegarde ton travail non commité s'il a changé."
                    .dark_gray(),
            )
            .centered(),
        ];
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    }
    let now = unix_now();
    let items: Vec<ListItem> = app
        .saves
        .iter()
        .map(|save| {
            ListItem::new(Line::from(vec![
                format!("{:<14}", relative_time(now, save.timestamp)).dark_gray(),
                format!("{}  ", save.short).dark_gray(),
                Span::raw(format!("Sauvegarde auto de {}", save.branch)),
            ]))
        })
        .collect();
    render_list(frame, app, area, block, items, app.saves_selected);
}

/// Onglet « Corbeille » : les ombres des branches supprimées.
fn draw_trash(frame: &mut Frame, area: Rect, app: &App, block: Block) {
    // Des sauvegardes retrouvées hors du dépôt (projet recloné) : on propose de les
    // récupérer, en bas du cadre. La touche, noire sur gris, est aussi cliquable.
    let block = if app.missing_backups > 0 {
        block.title_bottom(Line::from(vec![
            " i ".black().on_gray(),
            format!(
                " récupérer {} sauvegarde(s) retrouvée(s) hors du dépôt ",
                app.missing_backups
            )
            .yellow(),
        ]))
    } else {
        block
    };
    if app.trash.is_empty() {
        let text = vec![
            Line::default(),
            Line::from("La corbeille est vide.").centered(),
            Line::from(
                format!("L'ombre d'une branche supprimée y reste {TRASH_DAYS} jours.").dark_gray(),
            )
            .centered(),
        ];
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    }
    let now = unix_now();
    let items: Vec<ListItem> = app
        .trash
        .iter()
        .map(|entry| {
            let status = if entry.kept {
                "★ gardée".yellow()
            } else {
                // Jours restants, arrondis au-dessus : « encore 1 j » jusqu'à la dernière seconde.
                let remaining = (entry.deleted_at + TRASH_DAYS * 86_400).saturating_sub(now);
                format!("encore {} j", remaining.div_ceil(86_400)).dark_gray()
            };
            ListItem::new(Line::from(vec![
                entry.branch.clone().bold(),
                format!("   supprimée {}   ", relative_time(now, entry.deleted_at)).dark_gray(),
                status,
            ]))
        })
        .collect();
    render_list(frame, app, area, block, items, app.trash_selected);
}

fn render_list(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    block: Block,
    items: Vec<ListItem>,
    selected: usize,
) {
    register_rows(
        app,
        inner(area),
        items.len(),
        Some(selected),
        ClickAction::ListRow,
    );
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(list, area, &mut state);
}

/// Onglet « Historique Git » : tous les déplacements de HEAD, même hors de rewind.
fn draw_git_history(frame: &mut Frame, area: Rect, app: &App, block: Block) {
    if app.git_history.is_empty() {
        let text = vec![
            Line::default(),
            Line::from("Aucun historique Git pour l'instant.").centered(),
        ];
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    }

    let now = unix_now();
    let items: Vec<ListItem> = app
        .git_history
        .iter()
        .map(|entry| {
            let mut spans = vec![
                format!("{:<14}", relative_time(now, entry.timestamp)).dark_gray(),
                format!("{}  ", entry.short).dark_gray(),
                Span::raw(entry.description.clone()),
            ];
            if entry.lost {
                spans.push("   ⚠ perdu : aucune branche ne le contient".red().bold());
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    let mut state = ListState::default().with_selected(Some(app.git_selected));
    frame.render_stateful_widget(list, area, &mut state);
    register_rows(
        app,
        inner(area),
        app.git_history.len(),
        Some(app.git_selected),
        ClickAction::ListRow,
    );
}

/// Nombre maximum de commits listés dans l'aperçu d'un envoi.
const PUSH_MAX_COMMITS: usize = 8;

fn draw_push_popup(frame: &mut Frame, preview: &PushPreview) {
    let count = preview.commits.len();
    let mut text = vec![
        Line::from(vec![
            Span::raw("Envoyer "),
            preview.branch.clone().bold(),
            Span::raw(" sur "),
            preview.target.clone().cyan().bold(),
            Span::raw(" ?"),
        ]),
        Line::default(),
    ];
    if preview.sets_upstream {
        text.push(Line::from(
            "Nouvelle branche sur le distant : elle sera créée et reliée.".cyan(),
        ));
    }
    text.push(Line::from(
        format!("{count} commit{} à envoyer :", plural(count)).bold(),
    ));
    for subject in preview.commits.iter().rev().take(PUSH_MAX_COMMITS) {
        text.push(Line::from(vec![
            "  ↑ ".yellow(),
            Span::raw(subject.clone()),
        ]));
    }
    if count > PUSH_MAX_COMMITS {
        text.push(Line::from(
            format!("  … et {} autre(s)", count - PUSH_MAX_COMMITS).dark_gray(),
        ));
    }
    text.extend([
        Line::default(),
        Line::from("⚠ Un envoi ne peut pas être annulé : d'autres personnes".yellow()),
        Line::from("  pourront récupérer ces commits.".yellow()),
        Line::default(),
        Line::from(vec![
            " o ".black().on_gray(),
            " envoyer   ".into(),
            " n ".black().on_gray(),
            " non".into(),
        ]),
    ]);

    let area = popup_area(frame.area(), 70, text.len() as u16 + 2);
    let block = Block::bordered()
        .title(" Envoyer (push) ? ".bold())
        .border_style(Style::new().fg(Color::Yellow));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        area,
    );
}

/// Vue arbre : la carte des branches à gauche, les versions de la branche choisie à droite.
fn draw_tree(frame: &mut Frame, area: Rect, app: &App) {
    let [tree_area, versions_area] = if area.width < NARROW_WIDTH {
        Layout::vertical([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(area)
    } else {
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(area)
    };
    // On retient où l'arbre est dessiné, pour savoir sur quelle branche on clique.
    app.tree_area.set(tree_area);

    let block = Block::bordered()
        .title(
            format!(
                " Arbre du projet ({} branche{}) ",
                app.tree.len(),
                plural(app.tree.len())
            )
            .bold(),
        )
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(Color::Blue));

    let items: Vec<ListItem> = app
        .tree
        .iter()
        .map(|node| tree_line(node, app.shadows.contains(&node.branch.name)))
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    let mut state = ListState::default().with_selected(Some(app.tree_selected));
    frame.render_stateful_widget(list, tree_area, &mut state);

    draw_versions(frame, versions_area, app);
}

/// Une ligne de l'arbre : `│  ├─ f1.2  ● actuelle  ↑1`.
fn tree_line(node: &BranchNode, has_shadow: bool) -> ListItem<'static> {
    let mut prefix = String::new();
    for &ancestor_was_last in &node.ancestors_last {
        prefix.push_str(if ancestor_was_last { "   " } else { "│  " });
    }
    if node.depth > 0 {
        prefix.push_str(if node.is_last { "└─ " } else { "├─ " });
    }

    let branch = &node.branch;
    // Une branche supprimée reste sur la carte, en « fantôme ».
    if let Some(ghost) = &node.archived {
        let status = if ghost.merged {
            "fusionnée"
        } else {
            "abandonnée"
        };
        return ListItem::new(Line::from(vec![
            prefix.dark_gray(),
            format!("✝ {}", branch.name).dark_gray().italic(),
            format!("  supprimée · {status}").dark_gray(),
        ]));
    }

    let name = if branch.is_current {
        branch.name.clone().green().bold()
    } else {
        Span::raw(branch.name.clone())
    };
    let mut spans = vec![prefix.dark_gray(), name];
    if branch.is_current {
        spans.push("  ● actuelle".green());
    }
    if node.depth == 0 {
        spans.push("  racine du projet".dark_gray());
    }
    if branch.ahead > 0 {
        spans.push(format!("  ↑{}", branch.ahead).yellow());
    }
    if branch.behind > 0 {
        spans.push(format!("  ↓{}", branch.behind).magenta());
    }
    if let Some(parent) = &branch.merged_into {
        spans.push(format!("  ✓ fusionnée dans {parent}").green().dim());
    }
    if has_shadow {
        spans.push("  · ombre".dark_gray().italic());
    }
    ListItem::new(Line::from(spans))
}

/// Panneau des versions : les commits propres à la branche, numérotés.
fn draw_versions(frame: &mut Frame, area: Rect, app: &App) {
    let name = app
        .selected_branch()
        .map(|n| n.branch.name.as_str())
        .unwrap_or("?");
    let block = Block::bordered()
        .title(format!(" Versions de {name} ({}) ", app.versions.len()).bold())
        .border_style(Style::new().fg(Color::Blue));

    // Branche supprimée : on montre sa fiche.
    if let Some(ghost) = app.selected_branch().and_then(|n| n.archived.as_ref()) {
        let text = vec![
            Line::from("Branche supprimée, gardée sur la carte.".bold()),
            Line::from(if ghost.merged {
                "Tout son travail était déjà dans une autre branche (fusionnée)."
            } else {
                "Son travail n'avait été fusionné nulle part (abandonnée)."
            }),
            Line::default(),
            Line::from(format!(
                "Dernier commit : {}  « {} »",
                &ghost.commit[..7.min(ghost.commit.len())],
                ghost.subject
            )),
            Line::from(
                format!("Supprimée {}", relative_time(unix_now(), ghost.deleted_at)).dark_gray(),
            ),
            Line::default(),
            Line::from("Entrée : la recréer, ou la retirer de la carte.".dark_gray()),
        ];
        frame.render_widget(
            Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
            area,
        );
        return;
    }

    if app.versions.is_empty() {
        let text = vec![
            Line::default(),
            Line::from("Aucune version propre à cette branche.").centered(),
            Line::from("Ses commits apparaîtront ici, numérotés.".dark_gray()).centered(),
        ];
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    }

    let now = unix_now();
    let items: Vec<ListItem> = app
        .versions
        .iter()
        .map(|version| {
            ListItem::new(Line::from(vec![
                format!("{:>3}  ", version.number).blue().bold(),
                format!("{}  ", version.short).dark_gray(),
                Span::raw(version.subject.clone()),
                format!("  {}", relative_time(now, version.timestamp)).dark_gray(),
            ]))
        })
        .collect();
    frame.render_widget(List::new(items).block(block), area);
}

/// Menu d'actions d'une branche, à côté de l'arbre.
fn draw_branch_menu(
    frame: &mut Frame,
    app: &App,
    branch: &str,
    items: &[MenuItem],
    selected: usize,
) {
    let lines: Vec<ListItem> = items
        .iter()
        .map(|item| {
            let label = match item {
                MenuItem::Switch => "⎇  Aller sur cette branche".to_string(),
                MenuItem::Pull => "↓  Récupérer (pull)".to_string(),
                MenuItem::Push => "↑  Envoyer (push)".to_string(),
                MenuItem::Bisect => "?  Trouver le commit qui a cassé…".to_string(),
                MenuItem::Create => format!("+  Créer une branche depuis {branch}"),
                MenuItem::Rename => "✎  Renommer".to_string(),
                MenuItem::Delete => "-  Supprimer (annulable)".to_string(),
                MenuItem::Merge => "⤵  Fusionner dans la branche actuelle…".to_string(),
                MenuItem::Assemble => "⧉  Assembler une version avec une autre…".to_string(),
                MenuItem::Rebase => "↷  Rebaser la branche actuelle dessus…".to_string(),
                MenuItem::Recreate => "⎇  Recréer cette branche".to_string(),
                MenuItem::Forget => "×  Retirer de la carte".to_string(),
            };
            ListItem::new(label)
        })
        .collect();

    // Le menu s'ouvre à droite de l'arbre, à hauteur de la branche choisie.
    let tree = app.tree_area.get();
    let width = 44;
    let height = items.len() as u16 + 2;
    let screen = frame.area();
    let visible = tree.height.saturating_sub(2) as usize;
    let offset = (app.tree_selected + 1).saturating_sub(visible);
    let row = tree.y + 1 + (app.tree_selected - offset) as u16;
    let area = Rect {
        x: (tree.x + 6).min(screen.width.saturating_sub(width)),
        y: (row + 1).min(screen.height.saturating_sub(height)),
        width: width.min(screen.width),
        height: height.min(screen.height),
    };

    let block = Block::bordered()
        .title(format!(" {branch} ").bold())
        .border_style(Style::new().fg(Color::Blue));
    let list = List::new(lines)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_widget(Clear, area);
    frame.render_stateful_widget(list, area, &mut state);
    register_rows(
        app,
        inner(area),
        items.len(),
        Some(selected),
        ClickAction::MenuRow,
    );
}

fn draw_delete_popup(frame: &mut Frame, branch: &str) {
    let area = popup_area(frame.area(), 70, 8);
    let block = Block::bordered()
        .title(" Supprimer ? ".bold())
        .border_style(Style::new().fg(Color::Red));
    let text = vec![
        Line::from(vec![
            Span::raw("Supprimer la branche "),
            branch.to_string().bold(),
            Span::raw(" ?"),
        ]),
        Line::default(),
        Line::from("Son travail reste sauvegardé : u pour la restaurer."),
        Line::default(),
        Line::from(vec![
            " o ".black().on_gray(),
            " oui   ".into(),
            " n ".black().on_gray(),
            " non".into(),
        ]),
    ];
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: true }).block(block),
        area,
    );
}

/// Vue chronologie : toutes les actions, la plus récente en haut.
fn draw_timeline(frame: &mut Frame, area: Rect, app: &App) {
    // Les onglets dans le titre : l'actif est en couleur inversée.
    let mut title = Vec::new();
    // Le titre commence juste après le coin du cadre : chaque onglet y est cliquable.
    let mut x = area.x + 1;
    for tab in TimelineTab::ALL {
        let label = match tab {
            TimelineTab::Actions => format!(" Chronologie ({} actions) ", app.timeline.len()),
            TimelineTab::Git => " Historique Git ".to_string(),
            TimelineTab::Saves => " Sauvegardes auto ".to_string(),
            TimelineTab::Trash => " Corbeille ".to_string(),
        };
        let width = Span::raw(label.as_str()).width() as u16;
        click(
            app,
            Rect {
                x,
                y: area.y,
                width,
                height: 1,
            },
            ClickAction::Tab(tab),
        );
        x += width + 1;
        title.push(if tab == app.timeline_tab {
            label.bold().black().on_magenta()
        } else {
            label.dark_gray()
        });
        title.push(" ".into());
    }
    title.push(" ⇥ ".dark_gray());
    let block = Block::bordered()
        .title(Line::from(title))
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(Color::Magenta));

    match app.timeline_tab {
        TimelineTab::Actions => {}
        TimelineTab::Git => return draw_git_history(frame, area, app, block),
        TimelineTab::Saves => return draw_saves(frame, area, app, block),
        TimelineTab::Trash => return draw_trash(frame, area, app, block),
    }

    if app.timeline.is_empty() {
        let text = vec![
            Line::default(),
            Line::from("Aucune action pour l'instant.").centered(),
            Line::from("Chaque action faite avec rewind apparaîtra ici.".dark_gray()).centered(),
        ];
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    }

    let now = unix_now();
    let items: Vec<ListItem> = app
        .timeline
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let marker = if i == 0 {
                "● ".magenta()
            } else {
                "│ ".dark_gray()
            };
            ListItem::new(Line::from(vec![
                marker,
                format!("{:<14}", relative_time(now, entry.timestamp)).dark_gray(),
                Span::raw(entry.description.clone()),
            ]))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    let mut state = ListState::default().with_selected(Some(app.timeline_selected));
    frame.render_stateful_widget(list, area, &mut state);
    register_rows(
        app,
        inner(area),
        app.timeline.len(),
        Some(app.timeline_selected),
        ClickAction::ListRow,
    );
}

/// « à l'instant », « il y a 5 min », « il y a 2 h », « il y a 3 j ».
fn relative_time(now: u64, timestamp: u64) -> String {
    let seconds = now.saturating_sub(timestamp);
    match seconds {
        0..=59 => "à l'instant".to_string(),
        60..=3_599 => format!("il y a {} min", seconds / 60),
        3_600..=86_399 => format!("il y a {} h", seconds / 3_600),
        _ => format!("il y a {} j", seconds / 86_400),
    }
}

/// En-tête : nom du dépôt, branche, distant, dernière action.
fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let title = Line::from(vec![
        " rewind ".bold().black().on_cyan(),
        format!(" {} ", app.repo.name()).bold(),
    ]);
    let block = Block::bordered().title(title);

    let mut lines = match &app.status {
        Some(status) => vec![branch_line(status, app.last_save), remote_line(status)],
        None => vec![Line::from("…")],
    };
    lines.push(match app.last_action() {
        Some(action) => Line::from(vec![
            Span::raw("Dernière action : "),
            action.to_string().italic(),
            // Pendant une fusion en cours, c'est Échap (abandonner) qui défait tout.
            if app.merge.is_some() {
                "   (Échap pour abandonner la fusion)".dark_gray()
            } else {
                "   (u pour annuler)".dark_gray()
            },
        ]),
        None => Line::from("Aucune action pour l'instant.".dark_gray()),
    });
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn branch_line(status: &RepoStatus, last_save: Option<u64>) -> Line<'static> {
    let branch = &status.branch;
    let mut spans = vec![Span::raw("Branche : ")];

    if branch.detached {
        let short = branch
            .oid
            .as_deref()
            .map(|o| &o[..o.len().min(7)])
            .unwrap_or("?");
        spans.push(
            format!("aucune (HEAD détachée sur {short})")
                .yellow()
                .bold(),
        );
    } else {
        spans.push(branch.head.clone().green().bold());
    }

    if branch.oid.is_none() {
        spans.push("  (aucun commit pour l'instant)".dark_gray());
    }

    let conflicts = status.conflicts().count();
    if conflicts > 0 {
        spans.push(
            format!("   ⚠ {conflicts} fichier(s) en conflit")
                .red()
                .bold(),
        );
    }

    if let Some(saved) = last_save {
        spans.push(
            format!(
                "   · ombre sauvegardée {}",
                relative_time(unix_now(), saved)
            )
            .dark_gray()
            .italic(),
        );
    }
    Line::from(spans)
}

fn remote_line(status: &RepoStatus) -> Line<'static> {
    let branch = &status.branch;
    let Some(upstream) = &branch.upstream else {
        return Line::from("Distant : aucune branche distante suivie".dark_gray());
    };

    let mut spans = vec![
        Span::raw("Distant : "),
        upstream.clone().cyan(),
        Span::raw("   "),
    ];
    if branch.ahead == 0 && branch.behind == 0 {
        spans.push("✓ à jour".green());
    }
    if branch.ahead > 0 {
        spans.push(format!("↑ {} à envoyer  ", branch.ahead).yellow());
    }
    if branch.behind > 0 {
        spans.push(format!("↓ {} à récupérer", branch.behind).magenta());
    }
    Line::from(spans)
}

/// Message affiché quand il n'y a aucune modification.
fn draw_clean(frame: &mut Frame, area: Rect) {
    let text = vec![
        Line::default(),
        Line::from("✓ Rien à signaler".green().bold()).centered(),
        Line::from("Tout ton travail est enregistré dans un commit.").centered(),
    ];
    frame.render_widget(
        Paragraph::new(text)
            .wrap(Wrap { trim: true })
            .block(Block::bordered()),
        area,
    );
}

/// Les trois panneaux de fichiers.
fn draw_files(frame: &mut Frame, area: Rect, app: &App) {
    let constraints = [Constraint::Ratio(1, 3); 3];
    let areas: [Rect; 3] = if area.width < NARROW_WIDTH {
        Layout::vertical(constraints).areas(area)
    } else {
        Layout::horizontal(constraints).areas(area)
    };

    for (panel, area) in Panel::ALL.into_iter().zip(areas) {
        let (title, color) = match panel {
            Panel::Staged => ("Prêts à commit", Color::Green),
            Panel::Unstaged => ("Modifiés", Color::Yellow),
            Panel::Untracked => ("Non suivis", Color::Cyan),
        };
        let items: Vec<ListItem> = app
            .files(panel)
            .into_iter()
            .map(|file| match panel {
                Panel::Staged => change_item(file, file.index),
                Panel::Unstaged => change_item(file, file.worktree),
                Panel::Untracked => {
                    ListItem::new(Line::from(vec!["? ".cyan(), Span::raw(file.path.clone())]))
                }
            })
            .collect();

        let focused = panel == app.focus;
        let selected = app.selected[panel as usize];
        render_panel(
            frame,
            area,
            title,
            color,
            items,
            focused.then_some(selected),
        );
        // Chaque fichier est cliquable : un clic le choisit, un second l'indexe.
        register_rows(
            app,
            inner(area),
            app.files(panel).len(),
            focused.then_some(selected),
            |index| ClickAction::FileRow { panel, index },
        );
    }
}

fn change_item(file: &FileEntry, change: Option<Change>) -> ListItem<'static> {
    let Some(change) = change else {
        return ListItem::new(file.path.clone());
    };
    let color = match change {
        Change::Added => Color::Green,
        Change::Deleted => Color::Red,
        _ => Color::Yellow,
    };
    let path = match &file.orig_path {
        Some(orig) => format!("{orig} → {}", file.path),
        None => file.path.clone(),
    };
    ListItem::new(Line::from(vec![
        Span::styled(format!("{} ", change.symbol()), Style::new().fg(color)),
        Span::raw(path),
        Span::styled(
            format!("  {}", change.label()),
            Style::new().fg(Color::DarkGray),
        ),
    ]))
}

fn render_panel(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    color: Color,
    items: Vec<ListItem>,
    selected: Option<usize>,
) {
    let focused = selected.is_some();
    let title = format!(" {title} ({}) ", items.len());
    let border = if focused {
        Style::new().fg(color).add_modifier(Modifier::BOLD)
    } else if items.is_empty() {
        Style::new().fg(Color::DarkGray)
    } else {
        Style::new().fg(color)
    };
    let block = Block::bordered()
        .title(Span::styled(
            title,
            Style::new().fg(color).add_modifier(Modifier::BOLD),
        ))
        .border_style(border)
        .border_type(if focused {
            BorderType::Thick
        } else {
            BorderType::Plain
        });

    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    let mut state = ListState::default().with_selected(selected);
    frame.render_stateful_widget(list, area, &mut state);
}

/// Barre du bas : message du moment, puis raccourcis clavier.
fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    let flash = match &app.flash {
        Some(Flash::Success(text)) => Line::from(format!(" {text}").green()),
        Some(Flash::Error(text)) => Line::from(format!(" ⚠ {text}").red()),
        None => Line::default(),
    };

    let shortcuts: &[(&str, &str)] = match app.view {
        View::Files => &[
            ("␣", "indexer/retirer"),
            ("a", "tout indexer"),
            ("c", "commit"),
            ("v", "versions du fichier"),
            ("u", "annuler"),
            ("p", "récupérer"),
            ("P", "envoyer"),
            ("b", "arbre"),
            ("t", "chronologie"),
            ("o", "autre dépôt"),
            ("q", "quitter"),
        ],
        View::Timeline => &[
            ("↑↓", "choisir"),
            ("Entrée", "revenir / récupérer"),
            ("⇥", "onglet"),
            ("u", "annuler"),
            ("b", "arbre"),
            ("t", "fichiers"),
            ("q", "quitter"),
        ],
        View::Tree => &[
            ("↑↓", "choisir"),
            ("Entrée / clic droit", "menu"),
            ("u", "annuler"),
            ("p", "récupérer"),
            ("P", "envoyer"),
            ("f", "actualiser"),
            ("t", "chronologie"),
            ("b", "fichiers"),
            ("q", "quitter"),
        ],
        View::Bisect => match app.bisect {
            Some(BisectStep::Testing { .. }) => &[
                ("o", "ça marche"),
                ("n", "c'est cassé"),
                ("a", "automatique"),
                ("Échap", "abandonner"),
            ],
            _ => &[("Entrée", "fermer"), ("q", "quitter")],
        },
        View::FileHistory => &[
            ("← →", "voyager dans le temps"),
            ("Entrée", "revenir à cette version"),
            ("c", "comparer avec…"),
            ("Échap", "retour"),
            ("q", "quitter"),
        ],
        View::Conflicts => &[
            ("↑↓", "choisir"),
            ("m", "ma version"),
            ("l", "leur version"),
            ("e", "corrigé moi-même"),
            ("t", "terminer"),
            ("Échap", "abandonner"),
        ],
    };
    let mut hints = Vec::new();
    for (key, label) in shortcuts {
        hints.push(format!(" {key} ").black().on_gray());
        hints.push(format!(" {label}  ").into());
    }

    frame.render_widget(
        Paragraph::new(vec![flash, Line::from(hints)]).wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_input_popup(frame: &mut Frame, kind: &InputKind, text: &str) {
    let (title, color) = match kind {
        InputKind::Commit => (" Message du commit ".to_string(), Color::Green),
        InputKind::CreateBranch { from } => {
            (format!(" Nouvelle branche depuis {from} "), Color::Blue)
        }
        InputKind::RenameBranch { old } => (format!(" Renommer la branche {old} "), Color::Blue),
        InputKind::AssemblyName { .. } => (" Nom de la branche d'essai ".to_string(), Color::Cyan),
        InputKind::BisectCommand => (
            " Commande de test (réussit = ça marche) ".to_string(),
            Color::Yellow,
        ),
    };
    let area = popup_area(frame.area(), 70, 6);
    let block = Block::bordered()
        .title(title.bold())
        .border_style(Style::new().fg(color));
    let text = vec![
        Line::from(vec![
            Span::raw(text.to_string()),
            Span::styled("█", Style::new().fg(color)),
        ]),
        Line::default(),
        Line::from("Entrée valider · Échap abandonner".dark_gray()),
    ];
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        area,
    );
}

fn draw_undo_popup(frame: &mut Frame, description: &str) {
    let area = popup_area(frame.area(), 70, 9);
    let block = Block::bordered()
        .title(" Annuler ? ".bold())
        .border_style(Style::new().fg(Color::Yellow));
    let text = vec![
        Line::from("Annuler cette action ?"),
        Line::from(vec!["→ ".yellow(), description.to_string().bold()]),
        Line::default(),
        Line::from("L'état actuel est sauvegardé avant : appuie de nouveau sur u pour rétablir."),
        Line::default(),
        Line::from(vec![
            " o ".black().on_gray(),
            " oui   ".into(),
            " n ".black().on_gray(),
            " non".into(),
        ]),
    ];
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: true }).block(block),
        area,
    );
}

/// Nombre maximum de fichiers listés dans l'aperçu.
const PREVIEW_MAX_FILES: usize = 8;

/// Aperçu avant un retour en arrière. `intro` dit de quel retour il s'agit ;
/// `steps` : nombre d'actions rewind défaites (retour dans la chronologie), sinon `None`.
fn draw_rewind_popup(
    frame: &mut Frame,
    intro: &str,
    description: &str,
    steps: Option<usize>,
    preview: &RestorePreview,
) {
    let mut text = vec![
        Line::from(intro.to_string()),
        Line::from(vec!["→ ".magenta(), description.to_string().bold()]),
    ];
    if let Some(steps) = steps {
        text.push(Line::from(
            format!(
                "{steps} action{} ser{} défaite{}.",
                plural(steps),
                if steps > 1 { "ont" } else { "a" },
                plural(steps)
            )
            .dark_gray(),
        ));
    }
    text.push(Line::default());

    if preview.is_empty() {
        text.push(Line::from(
            "Aucun changement : tu es déjà dans cet état.".green(),
        ));
    } else {
        text.push(Line::from("Ce qui va changer :".bold()));
        if let Some((from, to)) = &preview.branch {
            text.push(Line::from(format!("  Branche : {from} → {to}")));
        }
        if let Some((from, to)) = &preview.commit {
            text.push(Line::from(format!("  Commit  : {from}")));
            text.push(Line::from(format!("         → {to}")));
        }
        for (change, path) in preview.changes.iter().take(PREVIEW_MAX_FILES) {
            let (symbol, label, color) = match change {
                Change::Added => ("+", "sera recréé", Color::Green),
                Change::Deleted => ("-", "sera supprimé", Color::Red),
                _ => ("~", "sera modifié", Color::Yellow),
            };
            text.push(Line::from(vec![
                Span::styled(format!("  {symbol} "), Style::new().fg(color)),
                Span::raw(path.clone()),
                Span::styled(format!("  {label}"), Style::new().fg(Color::DarkGray)),
            ]));
        }
        if preview.changes.len() > PREVIEW_MAX_FILES {
            text.push(Line::from(
                format!(
                    "  … et {} autre(s) fichier(s)",
                    preview.changes.len() - PREVIEW_MAX_FILES
                )
                .dark_gray(),
            ));
        }
        if !preview.staging.is_empty() {
            text.push(Line::from(format!(
                "  Prêts à commit : {} fichier(s) changeront d'état",
                preview.staging.len()
            )));
        }
    }

    text.push(Line::default());
    text.push(Line::from(
        "L'état actuel est sauvegardé avant : u pour rétablir.".dark_gray(),
    ));
    text.push(Line::from(vec![
        " o ".black().on_gray(),
        " oui   ".into(),
        " n ".black().on_gray(),
        " non".into(),
    ]));

    let height = text.len() as u16 + 2;
    let area = popup_area(frame.area(), 76, height);
    let block = Block::bordered()
        .title(" Revenir en arrière ? ".bold())
        .border_style(Style::new().fg(Color::Magenta));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
        area,
    );
}

fn plural(count: usize) -> &'static str {
    if count > 1 {
        "s"
    } else {
        ""
    }
}

/// Enregistre une zone cliquable.
fn click(app: &App, area: Rect, action: ClickAction) {
    app.clickables.borrow_mut().push(Clickable { area, action });
}

/// L'intérieur d'un cadre, sans sa bordure.
fn inner(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

/// Rend cliquables les lignes visibles d'une liste dessinée dans `area` (l'intérieur
/// du cadre). Même calcul de défilement que Ratatui : la ligne choisie reste visible.
fn register_rows(
    app: &App,
    area: Rect,
    count: usize,
    selected: Option<usize>,
    action: impl Fn(usize) -> ClickAction,
) {
    let visible = area.height as usize;
    let offset = selected.map_or(0, |s| (s + 1).saturating_sub(visible));
    for row in 0..visible.min(count.saturating_sub(offset)) {
        let line = Rect {
            y: area.y + row as u16,
            height: 1,
            ..area
        };
        click(app, line, action(offset + row));
    }
}

/// La touche que représente un bouton affiché (« o », « Entrée », « ␣ »…).
fn key_code(key: &str) -> Option<KeyCode> {
    match key {
        "␣" => Some(KeyCode::Char(' ')),
        "⇥" => Some(KeyCode::Tab),
        "Entrée" | "Entrée / clic droit" => Some(KeyCode::Enter),
        "Échap" => Some(KeyCode::Esc),
        k if k.chars().count() == 1 => k.chars().next().map(KeyCode::Char),
        _ => None, // « ↑↓ », « ← → » : à faire avec les flèches ou la molette.
    }
}

/// Parcourt l'écran dessiné et rend cliquable tout ce qui ressemble à une touche :
/// texte noir sur fond gris (` o `, ` u `, ` Échap `…), avec le libellé qui suit.
/// Ainsi, la barre de raccourcis et les boutons des fenêtres deviennent des boutons
/// sans que chaque fenêtre ait à s'en occuper.
fn register_key_buttons(buffer: &Buffer, app: &App) {
    let area = buffer.area;
    let is_key = |x: u16, y: u16| {
        let cell = &buffer[(x, y)];
        cell.bg == Color::Gray && cell.fg == Color::Black
    };
    for y in area.top()..area.bottom() {
        let mut x = area.left();
        while x < area.right() {
            if !is_key(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            let mut key = String::new();
            while x < area.right() && is_key(x, y) {
                key.push_str(buffer[(x, y)].symbol());
                x += 1;
            }
            // Le libellé qui suit, jusqu'à deux espaces consécutives.
            let mut end = x;
            let mut spaces = 0;
            while end < area.right() && !is_key(end, y) {
                if buffer[(end, y)].symbol() == " " {
                    spaces += 1;
                    if spaces == 2 {
                        break;
                    }
                } else {
                    spaces = 0;
                }
                end += 1;
            }
            if let Some(code) = key_code(key.trim()) {
                let button = Rect {
                    x: start,
                    y,
                    width: end - start,
                    height: 1,
                };
                click(app, button, ClickAction::Key(code));
            }
            x = end.max(x);
        }
    }
}

/// Rectangle centré de taille donnée (réduit si l'écran est plus petit).
fn popup_area(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    //! On dessine le HUD dans un terminal virtuel (`TestBackend`) et on lit le résultat.

    use std::path::{Path, PathBuf};
    use std::process::Command;

    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use ratatui::Terminal;
    use rewind_core::Repo;

    use crate::app::{App, MenuItem};

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn demo_repo() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rewind-ui-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "user.name", "Test"]);
        git(&dir, &["config", "user.email", "test@example.com"]);
        git(&dir, &["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.join("a.txt"), "v1").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        std::fs::write(dir.join("a.txt"), "v2").unwrap();
        std::fs::write(dir.join("notes.txt"), "brouillon").unwrap();
        dir
    }

    fn render(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| super::draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut screen = String::new();
        for y in 0..height {
            for x in 0..width {
                screen.push_str(buffer[(x, y)].symbol());
            }
            screen.push('\n');
        }
        screen
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::from(code));
    }

    #[test]
    fn parcours_complet_dans_le_hud() {
        let dir = demo_repo();
        let mut app = App::new(Repo::discover(&dir).unwrap());

        let screen = render(&app, 120, 20);
        println!("--- Au démarrage ---\n{screen}");
        assert!(screen.contains("Modifiés (1)"));
        assert!(screen.contains("Non suivis (1)"));
        assert!(screen.contains("▶ ~ a.txt"));

        // Espace : indexer a.txt
        press(&mut app, KeyCode::Char(' '));
        let screen = render(&app, 120, 20);
        println!("--- Après espace ---\n{screen}");
        assert!(screen.contains("Prêts à commit (1)"));
        assert!(screen.contains("Indexer a.txt"));

        // c : commit
        press(&mut app, KeyCode::Char('c'));
        for c in "Mon commit".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        let screen = render(&app, 120, 20);
        println!("--- Saisie du commit ---\n{screen}");
        assert!(screen.contains("Mon commit█"));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.last_action(), Some("Commit « Mon commit »"));

        // u : annuler, avec confirmation
        press(&mut app, KeyCode::Char('u'));
        let screen = render(&app, 120, 20);
        println!("--- Confirmation d'annulation ---\n{screen}");
        assert!(screen.contains("Annuler ?"));
        press(&mut app, KeyCode::Char('o'));
        let screen = render(&app, 120, 20);
        println!("--- Après annulation ---\n{screen}");
        assert!(
            screen.contains("Prêts à commit (1)"),
            "a.txt est de nouveau prêt à commit"
        );

        // Écran étroit : les panneaux s'empilent.
        println!("--- Écran étroit ---\n{}", render(&app, 60, 24));

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn l_arbre_des_branches_au_clavier_et_a_la_souris() {
        use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

        let dir = demo_repo();
        let mut app = App::new(Repo::discover(&dir).unwrap());

        // b : la vue arbre, placée sur la branche actuelle.
        press(&mut app, KeyCode::Char('b'));
        let screen = render(&app, 110, 22);
        println!("--- Arbre ---\n{screen}");
        assert!(screen.contains("Arbre du projet (1 branche)"));
        assert!(screen.contains("main  ● actuelle  racine du projet"));
        assert!(screen.contains("Versions de main (1)"));
        assert!(screen.contains("1  "), "la version 1 est numérotée");

        // Entrée : le menu de main (pas de « Aller sur » ni « Supprimer » : c'est la branche actuelle).
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 110, 22);
        println!("--- Menu de main ---\n{screen}");
        assert!(screen.contains("Créer une branche depuis main"));
        assert!(
            !screen.contains("Fusionner"),
            "on ne fusionne pas main dans elle-même"
        );
        assert!(!screen.contains("Aller sur cette branche"));

        // Créer f1 depuis main.
        choose(&mut app, MenuItem::Create);
        for c in "f1".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        let screen = render(&app, 110, 22);
        println!("--- Saisie du nom ---\n{screen}");
        assert!(screen.contains("Nouvelle branche depuis main"));
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 110, 22);
        println!("--- f1 créée ---\n{screen}");
        assert!(screen.contains("└─ f1"));
        assert_eq!(app.selected_branch().unwrap().branch.name, "f1");

        // Menu de f1 → « Aller sur cette branche » (première entrée).
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.repo.current_branch().as_deref(), Some("f1"));

        // Clic droit sur main (première ligne de l'arbre) : son menu s'ouvre.
        let area = app.tree_area.get();
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: area.x + 4,
            row: area.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        let screen = render(&app, 110, 22);
        println!("--- Clic droit sur main ---\n{screen}");
        assert_eq!(app.selected_branch().unwrap().branch.name, "main");
        assert!(screen.contains("Aller sur cette branche"));

        // Retour sur main, puis suppression de f1 avec confirmation, puis annulation.
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down); // f1
        press(&mut app, KeyCode::Enter); // menu de f1
        choose(&mut app, MenuItem::Delete);
        let screen = render(&app, 110, 22);
        println!("--- Confirmation de suppression ---\n{screen}");
        assert!(screen.contains("Supprimer la branche f1 ?"));
        press(&mut app, KeyCode::Char('o'));
        assert!(
            !render(&app, 110, 22).contains("└─ f1"),
            "f1 a disparu de l'arbre"
        );

        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char('o'));
        assert!(render(&app, 110, 22).contains("└─ f1"), "u restaure f1");

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn recuperer_un_commit_perdu_depuis_l_historique_git() {
        let dir = demo_repo();
        // Un commit fait puis effacé par un `reset --hard` tapé hors de rewind.
        git(&dir, &["commit", "-q", "-am", "Travail précieux"]);
        let output = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let lost = String::from_utf8_lossy(&output.stdout).trim().to_string();
        git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);

        let mut app = App::new(Repo::discover(&dir).unwrap());
        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::Tab);
        let screen = render(&app, 110, 20);
        println!("--- Historique Git ---\n{screen}");
        assert!(screen.contains("Historique Git"));
        assert!(screen.contains("Reset vers HEAD~1"));
        assert!(screen.contains("Commit « Travail précieux »   ⚠ perdu"));

        // Le commit perdu → menu → « Ramener la branche actuelle ici ».
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 110, 20);
        println!("--- Menu ---\n{screen}");
        assert!(screen.contains("Créer une branche sur ce commit"));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 110, 24);
        println!("--- Aperçu ---\n{screen}");
        assert!(screen.contains("Ramener la branche actuelle sur ce commit"));
        assert!(screen.contains("Commit  :"));
        assert!(
            !screen.contains("notes.txt"),
            "le fichier non suivi n'est pas concerné"
        );

        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.repo.run(&["rev-parse", "HEAD"]).unwrap().trim(), lost);
        assert!(app.last_action().unwrap().starts_with("Ramener main sur"));

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn un_projet_reclone_recupere_ses_sauvegardes_hors_du_depot() {
        let base = std::env::temp_dir().join(format!(
            "rewind-ui-copies-{}-{}",
            std::process::id(),
            crate::app::unix_now()
        ));
        let project = "https://exemple.fr/boutique.git";

        // Premier dossier : du travail non commité, sauvegardé et copié hors du dépôt.
        let first = demo_repo();
        git(&first, &["remote", "add", "origin", project]);
        let mut app = App::new(Repo::discover(&first).unwrap());
        app.backup = Some(base.clone());
        app.autosave();

        // « Reclonage » : un autre dossier du même projet, sans ces sauvegardes.
        let second = demo_repo();
        git(&second, &["remote", "add", "origin", project]);
        let mut app = App::new(Repo::discover(&second).unwrap());
        app.backup = Some(base.clone());

        // t, puis ⇥ ⇥ ⇥ : la corbeille propose de les récupérer.
        press(&mut app, KeyCode::Char('t'));
        for _ in 0..3 {
            press(&mut app, KeyCode::Tab);
        }
        let screen = render(&app, 110, 22);
        println!("--- Corbeille d'un projet recloné ---\n{screen}");
        assert!(screen.contains("récupérer 1 sauvegarde(s) retrouvée(s) hors du dépôt"));

        press(&mut app, KeyCode::Char('i'));
        assert_eq!(app.trash.len(), 1, "la sauvegarde est dans la corbeille");
        assert!(app.trash[0].kept);
        assert_eq!(app.missing_backups, 0, "plus rien à récupérer");

        for dir in [first, second, base] {
            std::fs::remove_dir_all(dir).ok();
        }
    }

    #[test]
    fn annuler_un_commit_envoye_propose_un_commit_inverse() {
        // Un dépôt distant « nu » à côté, et un commit déjà envoyé.
        let dir = demo_repo();
        let remote = dir.with_extension("distant");
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "-q", "--bare", "-b", "main"]);
        git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
        git(&dir, &["push", "-q", "-u", "origin", "main"]);
        let mut app = App::new(Repo::discover(&dir).unwrap());
        app.repo.stage_all().unwrap();
        app.repo.commit("Version 2 de a").unwrap();
        git(&dir, &["push", "-q"]);
        // Ces actions sont faites sans passer par les touches : on rafraîchit le HUD.
        app.refresh();

        // u, puis o : au lieu d'annuler, rewind explique et propose le revert.
        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char('o'));
        let screen = render(&app, 100, 24);
        println!("--- Commit déjà envoyé ---\n{screen}");
        assert!(screen.contains("Commit déjà envoyé"));
        assert!(screen.contains("Version 2 de a"));
        assert!(screen.contains("défaire par un commit inverse"));

        press(&mut app, KeyCode::Char('o'));
        assert!(app
            .last_action()
            .unwrap()
            .starts_with("Défaire « Version 2 de a »"));
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "v1");
        for path in [dir, remote] {
            std::fs::remove_dir_all(path).ok();
        }
    }

    #[test]
    fn memoire_locale_sauvegardes_et_corbeille() {
        let dir = demo_repo(); // a.txt modifié (« v2 »), notes.txt non suivi
        let mut app = App::new(Repo::discover(&dir).unwrap());

        // La sauvegarde automatique (faite toutes les 30 s par la boucle principale).
        app.autosave();
        let screen = render(&app, 110, 22);
        assert!(screen.contains("· ombre sauvegardée à l'instant"));

        // L'accident, hors de rewind : le travail non commité est effacé.
        git(&dir, &["reset", "-q", "--hard"]);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "v1");

        // t, puis ⇥ ⇥ : l'onglet des sauvegardes.
        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Tab);
        let screen = render(&app, 110, 22);
        println!("--- Sauvegardes auto ---\n{screen}");
        assert!(screen.contains("Sauvegarde auto de main"));

        // Restaurer un seul fichier : a.txt.
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 110, 22);
        println!("--- Choix du fichier ---\n{screen}");
        assert!(screen.contains("Quel fichier restaurer"));
        assert!(screen.contains("a.txt"));
        press(&mut app, KeyCode::Enter);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "v2");

        // La corbeille : une branche supprimée hors de rewind garde son ombre.
        app.repo.create_branch("f1", "main").unwrap();
        app.repo.switch_branch("f1").unwrap();
        std::fs::write(dir.join("f1.txt"), "travail de f1").unwrap();
        app.autosave();
        std::fs::remove_file(dir.join("f1.txt")).unwrap();
        git(&dir, &["switch", "-q", "main"]);
        git(&dir, &["branch", "-q", "-D", "f1"]);
        app.autosave(); // range l'ombre de f1 dans la corbeille

        press(&mut app, KeyCode::Tab);
        let screen = render(&app, 110, 22);
        println!("--- Corbeille ---\n{screen}");
        assert!(screen.contains("f1"));
        assert!(screen.contains("encore 7 j"));

        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 110, 22);
        println!("--- Menu de l'ombre ---\n{screen}");
        assert!(screen.contains("Recréer la branche"));
        press(&mut app, KeyCode::Enter);
        assert!(
            app.repo
                .run(&["rev-parse", "-q", "--verify", "refs/heads/f1"])
                .is_ok(),
            "f1 est recréée"
        );

        std::fs::remove_dir_all(dir).ok();
    }

    /// Un projet où « Étape 3 » casse calc.txt. Renvoie le dépôt et le hash de « Calcul ».
    fn repo_with_regression() -> (PathBuf, String) {
        let dir = demo_repo();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "Mise en place"]);
        let steps = [
            ("calc.txt", "ok", "Calcul"),
            ("journal.txt", "2", "Étape 2"),
            ("calc.txt", "bug", "Étape 3"),
            ("journal.txt", "4", "Étape 4"),
            ("journal.txt", "5", "Étape 5"),
        ];
        let mut good = String::new();
        for (file, content, message) in steps {
            std::fs::write(dir.join(file), content).unwrap();
            git(&dir, &["add", file]);
            git(&dir, &["commit", "-q", "-m", message]);
            if message == "Calcul" {
                let out = Command::new("git")
                    .arg("-C")
                    .arg(&dir)
                    .args(["rev-parse", "HEAD"])
                    .output()
                    .unwrap();
                good = String::from_utf8_lossy(&out.stdout).trim().to_string();
            }
        }
        (dir, good)
    }

    #[test]
    fn trouver_le_commit_fautif_dans_le_hud() {
        let (dir, _) = repo_with_regression();
        let mut app = App::new(Repo::discover(&dir).unwrap());

        // b → menu de main → « Trouver le commit qui a cassé… » (après Récupérer, Envoyer).
        press(&mut app, KeyCode::Char('b'));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 100, 24);
        println!("--- Dernière version qui marchait ? ---\n{screen}");
        assert!(screen.contains("Quelle est la dernière version qui marchait ?"));

        // Les versions, de la plus récente à la plus ancienne : Étape 4, 3, 2, Calcul…
        for _ in 0..3 {
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 100, 24);
        println!("--- Première version à tester ---\n{screen}");
        assert!(screen.contains("est-ce que ça marche ?"));
        assert!(screen.contains("commits suspects"));

        // On répond comme un humain : on regarde le fichier.
        while matches!(app.bisect, Some(rewind_core::BisectStep::Testing { .. })) {
            let works = std::fs::read_to_string(dir.join("calc.txt")).unwrap() == "ok";
            press(&mut app, KeyCode::Char(if works { 'o' } else { 'n' }));
        }
        let screen = render(&app, 100, 24);
        println!("--- Coupable trouvé ---\n{screen}");
        assert!(screen.contains("Trouvé !"));
        assert!(screen.contains("« Étape 3 »"));
        assert!(screen.contains("calc.txt"));
        assert_eq!(app.repo.current_branch().as_deref(), Some("main"));

        press(&mut app, KeyCode::Enter);
        assert_eq!(app.view, crate::app::View::Files);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn trouver_le_commit_fautif_automatiquement_dans_le_hud() {
        let (dir, good) = repo_with_regression();
        let app = App::new(Repo::discover(&dir).unwrap());
        let result = app.repo.bisect_start(&good);
        assert!(result.is_ok());
        // Comme si on avait relancé rewind pendant la recherche : elle reprend.
        let mut app2 = App::new(Repo::discover(&dir).unwrap());
        assert_eq!(app2.view, crate::app::View::Bisect);
        drop(app);

        press(&mut app2, KeyCode::Char('a'));
        for _ in 0.."cargo test".len() {
            press(&mut app2, KeyCode::Backspace);
        }
        type_text(&mut app2, &format!("git diff --quiet {good} -- calc.txt"));
        press(&mut app2, KeyCode::Enter);
        assert!(render(&app2, 100, 24).contains("Recherche automatique"));
        app2.run_pending();
        let screen = render(&app2, 100, 24);
        println!("--- Recherche automatique ---\n{screen}");
        assert!(screen.contains("« Étape 3 »"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn fusionner_avec_apercu_dans_le_hud() {
        let dir = demo_repo();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "Mise en place"]);
        // f1 : un nouveau fichier. f2 : un conflit avec main sur a.txt.
        git(&dir, &["switch", "-q", "-c", "f1"]);
        std::fs::write(dir.join("f1.txt"), "travail de f1").unwrap();
        git(&dir, &["add", "f1.txt"]);
        git(&dir, &["commit", "-q", "-m", "Formulaire de f1"]);
        git(&dir, &["switch", "-q", "-c", "f2", "main"]);
        std::fs::write(dir.join("a.txt"), "version de f2").unwrap();
        git(&dir, &["commit", "-q", "-am", "a.txt sur f2"]);
        git(&dir, &["switch", "-q", "main"]);
        std::fs::write(dir.join("a.txt"), "version de main").unwrap();
        git(&dir, &["commit", "-q", "-am", "a.txt sur main"]);

        let mut app = App::new(Repo::discover(&dir).unwrap());
        press(&mut app, KeyCode::Char('b'));
        let row =
            |app: &App, name: &str| app.tree.iter().position(|n| n.branch.name == name).unwrap();
        // Menu de f1 → Fusionner.
        app.tree_selected = row(&app, "f1");
        press(&mut app, KeyCode::Enter);
        choose(&mut app, MenuItem::Merge);
        let screen = render(&app, 100, 26);
        println!("--- Aperçu de la fusion de f1 ---\n{screen}");
        assert!(screen.contains("Fusionner f1 dans main ?"));
        assert!(screen.contains("1 commit apporté"));
        assert!(screen.contains("+ f1.txt"));
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.last_action(), Some("Fusionner f1 dans main"));
        assert!(dir.join("f1.txt").exists());

        // f2 est en conflit : l'aperçu le dit.
        app.tree_selected = row(&app, "f2");
        press(&mut app, KeyCode::Enter);
        choose(&mut app, MenuItem::Merge);
        let screen = render(&app, 100, 26);
        println!("--- Aperçu avec conflit ---\n{screen}");
        assert!(screen.contains("1 conflit"));
        assert!(screen.contains("⚠ a.txt"));
        assert!(screen.contains("fusionner et résoudre les conflits"));

        // o : la fusion démarre et la vue de résolution s'ouvre.
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.view, crate::app::View::Conflicts);
        let screen = render(&app, 100, 26);
        println!("--- Résolution des conflits ---\n{screen}");
        assert!(screen.contains("1 conflit à résoudre"));
        assert!(screen.contains("Fusion de f2 dans main"));
        assert!(screen.contains("Ta version (main)"));
        assert!(screen.contains("│ version de main"));
        assert!(screen.contains("Leur version (f2)"));
        assert!(screen.contains("│ version de f2"));

        // l : garder leur version, puis t : terminer.
        press(&mut app, KeyCode::Char('l'));
        let screen = render(&app, 100, 26);
        println!("--- Tout est résolu ---\n{screen}");
        assert!(screen.contains("Tous les conflits sont résolus"));
        press(&mut app, KeyCode::Char('t'));
        assert_eq!(app.view, crate::app::View::Files);
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "version de f2"
        );

        // u défait toute la fusion.
        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "version de main"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn cycle_de_vie_des_branches_dans_l_arbre() {
        let dir = demo_repo();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "Mise en place"]);
        let repo = Repo::discover(&dir).unwrap();
        repo.create_branch("f1", "main").unwrap();
        git(&dir, &["switch", "-q", "f1"]);
        std::fs::write(dir.join("f1.txt"), "f1").unwrap();
        git(&dir, &["add", "f1.txt"]);
        git(&dir, &["commit", "-q", "-m", "Travail de f1"]);
        git(&dir, &["switch", "-q", "main"]);
        repo.merge("f1").unwrap();

        let mut app = App::new(repo);
        press(&mut app, KeyCode::Char('b'));
        let screen = render(&app, 100, 20);
        println!("--- Branche fusionnée ---\n{screen}");
        assert!(screen.contains("f1  ✓ fusionnée dans main"));

        // Supprimée : elle reste sur la carte, en fantôme.
        app.repo.delete_branch("f1").unwrap();
        app.refresh();
        let screen = render(&app, 100, 20);
        println!("--- Fantôme ---\n{screen}");
        assert!(screen.contains("✝ f1  supprimée · fusionnée"));

        // Son menu : la recréer.
        app.tree_selected = app.tree.iter().position(|n| n.branch.name == "f1").unwrap();
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 100, 20);
        assert!(screen.contains("Recréer cette branche"));
        assert!(screen.contains("Retirer de la carte"));
        press(&mut app, KeyCode::Enter);
        assert!(app
            .repo
            .run(&["rev-parse", "-q", "--verify", "refs/heads/f1"])
            .is_ok());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn comparer_deux_versions_d_un_fichier() {
        let dir = demo_repo();
        for (content, message) in [("v2", "Deuxième version"), ("v3", "Troisième version")] {
            std::fs::write(dir.join("a.txt"), content).unwrap();
            git(&dir, &["commit", "-q", "-am", message]);
        }
        std::fs::write(dir.join("a.txt"), "v4 en cours").unwrap();
        let mut app = App::new(Repo::discover(&dir).unwrap());
        press(&mut app, KeyCode::Char('v'));

        // Version 1 comme référence, puis retour à la version 3.
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Char('c'));
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        let screen = render(&app, 100, 24);
        println!("--- Comparaison ---\n{screen}");
        assert!(screen.contains("◆──●──◉"), "la référence est marquée ◆");
        assert!(screen.contains("De la version 1 à la version 3"));
        assert!(screen.contains("- v1"));
        assert!(screen.contains("+ v3"));

        // c de nouveau : retour à « ce que la version a changé ».
        press(&mut app, KeyCode::Char('c'));
        assert!(render(&app, 100, 24).contains("Ce que la version 3 a changé"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn voyager_dans_l_historique_d_un_fichier() {
        let dir = demo_repo(); // a.txt « v1 » commité, puis modifié
        for (content, message) in [("v2", "Deuxième version"), ("v3", "Troisième version")] {
            std::fs::write(dir.join("a.txt"), content).unwrap();
            git(&dir, &["commit", "-q", "-am", message]);
        }
        std::fs::write(dir.join("a.txt"), "v4 en cours").unwrap();

        let mut app = App::new(Repo::discover(&dir).unwrap());
        // a.txt est sélectionné dans « Modifiés » : v ouvre son historique.
        press(&mut app, KeyCode::Char('v'));
        assert_eq!(app.view, crate::app::View::FileHistory);
        let screen = render(&app, 100, 24);
        println!("--- Historique de a.txt ---\n{screen}");
        assert!(screen.contains("Historique de a.txt"));
        assert!(
            screen.contains("●──●──◉"),
            "la barre de temps, sur la dernière version"
        );
        assert!(screen.contains("Version 3 / 3"));
        assert!(screen.contains("+ v3"));

        // ← : on remonte à la version 1, puis on y revient.
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Left);
        let screen = render(&app, 100, 24);
        println!("--- Version 1 ---\n{screen}");
        assert!(screen.contains("◉──●──●"));
        press(&mut app, KeyCode::Enter);
        assert!(render(&app, 100, 24).contains("Revenir à cette version ?"));
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "v1");

        // u : le travail en cours revient.
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "v4 en cours"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn assembler_deux_versions_dans_le_hud() {
        let dir = demo_repo();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "Mise en place"]);
        let repo = Repo::discover(&dir).unwrap();
        for name in ["f1", "f2"] {
            repo.create_branch(name, "main").unwrap();
            git(&dir, &["switch", "-q", name]);
            for v in 1..=3 {
                std::fs::write(dir.join(format!("{name}.txt")), format!("{name} v{v}")).unwrap();
                git(&dir, &["add", "-A"]);
                git(
                    &dir,
                    &["commit", "-q", "-m", &format!("{name} version {v}")],
                );
            }
            git(&dir, &["switch", "-q", "main"]);
        }

        let mut app = App::new(repo);
        press(&mut app, KeyCode::Char('b'));
        app.tree_selected = app.tree.iter().position(|n| n.branch.name == "f1").unwrap();
        press(&mut app, KeyCode::Enter);
        choose(&mut app, MenuItem::Assemble);
        let screen = render(&app, 100, 24);
        println!("--- Quelle version de f1 ? ---\n{screen}");
        assert!(screen.contains("Assembler : quelle version de f1 ?"));

        // f1 v2 (la plus récente est en haut : v3, puis v2).
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        // Avec f2 (seule autre branche que main : main est en haut de la liste).
        let crate::app::Mode::AssemblePick { options, .. } = &app.mode else {
            panic!("choix de la branche attendu");
        };
        let f2 = options.iter().position(|o| o.value == "f2").unwrap();
        for _ in 0..f2 {
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Enter);
        // f2 v3 (en haut).
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 100, 24);
        assert!(screen.contains("essai-f1-v2-f2-v3"), "nom proposé");
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 100, 26);
        println!("--- Aperçu de l'assemblage ---\n{screen}");
        assert!(screen.contains("Créer la branche d'essai essai-f1-v2-f2-v3"));
        assert!(screen.contains("✓ Aucun conflit."));

        press(&mut app, KeyCode::Char('o'));
        assert_eq!(
            app.repo.current_branch().as_deref(),
            Some("essai-f1-v2-f2-v3")
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("f1.txt")).unwrap(),
            "f1 v2"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("f2.txt")).unwrap(),
            "f2 v3"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rebaser_avec_apercu_dans_le_hud() {
        let dir = demo_repo();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "Mise en place"]);
        let repo = Repo::discover(&dir).unwrap();
        repo.create_branch("f1", "main").unwrap();
        repo.switch_branch("f1").unwrap();
        std::fs::write(dir.join("f1.txt"), "f1").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "Travail de f1"]);
        git(&dir, &["switch", "-q", "main"]);
        std::fs::write(dir.join("main.txt"), "m").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "Nouveauté de main"]);
        git(&dir, &["switch", "-q", "f1"]);

        let mut app = App::new(repo);
        press(&mut app, KeyCode::Char('b'));
        app.tree_selected = app
            .tree
            .iter()
            .position(|n| n.branch.name == "main")
            .unwrap();
        press(&mut app, KeyCode::Enter);
        choose(&mut app, MenuItem::Rebase);
        let screen = render(&app, 100, 24);
        println!("--- Aperçu du rebase ---\n{screen}");
        assert!(screen.contains("Rejouer les commits de f1 par-dessus main ?"));
        assert!(screen.contains("↷ Travail de f1"));
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.last_action(), Some("Rebaser f1 sur main"));
        assert!(
            dir.join("main.txt").exists(),
            "f1 part maintenant du dernier main"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    /// Clique (bouton gauche) sur un texte affiché à l'écran. On cherche depuis le
    /// bas : la barre de boutons passe avant un même mot écrit dans l'en-tête.
    fn click_text(app: &mut App, text: &str) {
        use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        let (width, height) = (110, 24);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| super::draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        for y in (0..height).rev() {
            let cells: Vec<String> = (0..width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect();
            let line: String = cells.concat();
            let Some(byte) = line.find(text) else {
                continue;
            };
            // L'octet trouvé → la colonne : on compte les cases jusqu'à lui.
            let mut length = 0;
            let column = cells
                .iter()
                .position(|cell| {
                    let reached = length >= byte;
                    length += cell.len();
                    reached
                })
                .unwrap() as u16;
            app.on_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row: y,
                modifiers: KeyModifiers::NONE,
            });
            return;
        }
        panic!("« {text} » introuvable à l'écran");
    }

    #[test]
    fn le_hud_se_pilote_a_la_souris() {
        use crate::app::{Mode, Panel, TimelineTab, View};
        let dir = demo_repo(); // a.txt modifié, notes.txt non suivi
        let mut app = App::new(Repo::discover(&dir).unwrap());

        // Un clic choisit le fichier, un second l'indexe.
        click_text(&mut app, "notes.txt");
        assert_eq!(app.focus, Panel::Untracked);
        click_text(&mut app, "notes.txt");
        assert_eq!(app.last_action(), Some("Indexer notes.txt"));

        // Le bouton « annuler » de la barre, puis le bouton « oui » de la fenêtre.
        click_text(&mut app, "annuler");
        assert!(matches!(app.mode, Mode::ConfirmUndo { .. }));
        click_text(&mut app, "oui");
        assert_eq!(
            app.last_action(),
            Some("Annuler : Indexer notes.txt"),
            "l'annulation est faite à la souris"
        );

        // Le bouton « chronologie », puis l'onglet « Historique Git ».
        click_text(&mut app, "chronologie");
        assert_eq!(app.view, View::Timeline);
        click_text(&mut app, "Historique Git");
        assert_eq!(app.timeline_tab, TimelineTab::Git);

        // Le bouton « arbre », le menu de main, puis une entrée du menu.
        click_text(&mut app, "arbre");
        assert_eq!(app.view, View::Tree);
        press(&mut app, KeyCode::Enter);
        click_text(&mut app, "Créer une branche depuis main");
        assert!(
            matches!(app.mode, Mode::Input { .. }),
            "la saisie du nom s'ouvre"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    /// Dans le menu d'une branche ouvert, choisit une entrée par son nom (plutôt
    /// que par sa position, qui change quand on ajoute des entrées).
    fn choose(app: &mut App, item: MenuItem) {
        let crate::app::Mode::BranchMenu { items, .. } = &app.mode else {
            panic!("aucun menu de branche ouvert");
        };
        let index = items
            .iter()
            .position(|i| *i == item)
            .unwrap_or_else(|| panic!("{item:?} absent du menu"));
        for _ in 0..index {
            press(app, KeyCode::Down);
        }
        press(app, KeyCode::Enter);
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    #[test]
    fn envoyer_avec_apercu_puis_confirmation() {
        // Un dépôt distant sur le disque, et un clone où l'on travaille.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let remote = std::env::temp_dir().join(format!("rewind-ui-distant-{nanos}"));
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "-q", "--bare", "-b", "main"]);
        let dir = demo_repo();
        git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
        git(&dir, &["push", "-q", "-u", "origin", "main"]);
        git(&dir, &["commit", "-q", "-am", "Nouvelle version de a"]);

        let mut app = App::new(Repo::discover(&dir).unwrap());
        press(&mut app, KeyCode::Char('P'));
        let screen = render(&app, 100, 24);
        println!("--- Aperçu de l'envoi ---\n{screen}");
        assert!(screen.contains("Envoyer main sur origin/main ?"));
        assert!(screen.contains("1 commit à envoyer"));
        assert!(screen.contains("↑ Nouvelle version de a"));
        assert!(screen.contains("ne peut pas être annulé"));

        // o : le message « en cours » s'affiche, puis la boucle lance l'envoi.
        press(&mut app, KeyCode::Char('o'));
        assert!(render(&app, 100, 24).contains("Envoi en cours"));
        app.run_pending();
        let screen = render(&app, 100, 24);
        println!("--- Après l'envoi ---\n{screen}");
        assert!(screen.contains("un envoi ne s'annule pas"));
        assert!(screen.contains("à jour"), "plus rien à envoyer");

        // Plus rien à envoyer : pas de fenêtre, juste un message.
        press(&mut app, KeyCode::Char('P'));
        assert!(matches!(app.mode, crate::app::Mode::Normal));

        std::fs::remove_dir_all(dir).ok();
        std::fs::remove_dir_all(remote).ok();
    }

    #[test]
    fn revenir_en_arriere_depuis_la_chronologie() {
        let dir = demo_repo();
        let mut app = App::new(Repo::discover(&dir).unwrap());

        press(&mut app, KeyCode::Char(' ')); // Indexer a.txt
        press(&mut app, KeyCode::Char('c'));
        for c in "Premier".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter); // Commit « Premier »
        std::fs::write(dir.join("plus-tard.txt"), "créé après").unwrap();
        press(&mut app, KeyCode::Char('a')); // Tout indexer

        press(&mut app, KeyCode::Char('t'));
        let screen = render(&app, 100, 20);
        println!("--- Chronologie ---\n{screen}");
        assert!(screen.contains("Chronologie (3 actions)"));
        assert!(screen.contains("à l'instant"));

        // On descend jusqu'à « Indexer a.txt » (la plus ancienne) et on valide.
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        let screen = render(&app, 100, 30);
        println!("--- Aperçu ---\n{screen}");
        assert!(screen.contains("3 actions seront défaites"));
        assert!(screen.contains("plus-tard.txt  sera supprimé"));

        press(&mut app, KeyCode::Char('o'));
        let screen = render(&app, 100, 20);
        println!("--- Après le retour en arrière ---\n{screen}");
        assert_eq!(app.last_action(), Some("Revenir avant : Indexer a.txt"));
        assert!(!dir.join("plus-tard.txt").exists());

        // u rétablit tout.
        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char('o'));
        assert!(dir.join("plus-tard.txt").exists());

        std::fs::remove_dir_all(dir).ok();
    }
}
