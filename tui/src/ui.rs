//! Dessin de l'interface (le HUD).

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use rewind_core::{Change, FileEntry, RepoStatus, RestorePreview};

use crate::app::{App, Flash, Mode, Panel, View};

/// En dessous de cette largeur, les panneaux s'empilent verticalement.
const NARROW_WIDTH: u16 = 90;

pub fn draw(frame: &mut Frame, app: &App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(5),
        Constraint::Min(5),
        Constraint::Length(2),
    ])
    .areas(frame.area());

    draw_header(frame, header, app);

    match (app.view, &app.status) {
        (View::Timeline, _) => draw_timeline(frame, body, app),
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
        Mode::Commit { message } => draw_commit_popup(frame, message),
        Mode::ConfirmUndo { description } => draw_undo_popup(frame, description),
        Mode::ConfirmRewind {
            entry,
            steps,
            preview,
        } => draw_rewind_popup(frame, &entry.description, *steps, preview),
    }
}

/// Vue chronologie : toutes les actions, la plus récente en haut.
fn draw_timeline(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered()
        .title(format!(" Chronologie ({} actions) ", app.timeline.len()).bold())
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(Color::Magenta));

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

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// En-tête : nom du dépôt, branche, distant, dernière action.
fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let title = Line::from(vec![
        " rewind ".bold().black().on_cyan(),
        format!(" {} ", app.repo.name()).bold(),
    ]);
    let block = Block::bordered().title(title);

    let mut lines = match &app.status {
        Some(status) => vec![branch_line(status), remote_line(status)],
        None => vec![Line::from("…")],
    };
    lines.push(match app.last_action() {
        Some(action) => Line::from(vec![
            Span::raw("Dernière action : "),
            action.to_string().italic(),
            "   (u pour annuler)".dark_gray(),
        ]),
        None => Line::from("Aucune action pour l'instant.".dark_gray()),
    });
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn branch_line(status: &RepoStatus) -> Line<'static> {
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
            ("u", "annuler"),
            ("t", "chronologie"),
            ("⇥", "panneau"),
            ("q", "quitter"),
        ],
        View::Timeline => &[
            ("↑↓", "choisir"),
            ("Entrée", "revenir juste avant"),
            ("u", "annuler"),
            ("t", "fichiers"),
            ("q", "quitter"),
        ],
    };
    let mut hints = Vec::new();
    for (key, label) in shortcuts {
        hints.push(format!(" {key} ").black().on_gray());
        hints.push(format!(" {label}  ").into());
    }

    frame.render_widget(Paragraph::new(vec![flash, Line::from(hints)]), area);
}

fn draw_commit_popup(frame: &mut Frame, message: &str) {
    let area = popup_area(frame.area(), 70, 6);
    let block = Block::bordered()
        .title(" Message du commit ".bold())
        .border_style(Style::new().fg(Color::Green));
    let text = vec![
        Line::from(vec![Span::raw(message.to_string()), "█".green()]),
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

fn draw_rewind_popup(frame: &mut Frame, description: &str, steps: usize, preview: &RestorePreview) {
    let mut text = vec![
        Line::from("Revenir à l'état juste avant :"),
        Line::from(vec!["→ ".magenta(), description.to_string().bold()]),
        Line::from(
            format!(
                "{steps} action{} ser{} défaite{}.",
                plural(steps),
                if steps > 1 { "ont" } else { "a" },
                plural(steps)
            )
            .dark_gray(),
        ),
        Line::default(),
    ];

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

    use crate::app::App;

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
