//! Dessin de l'interface (le HUD).

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use rewind_core::{Change, FileEntry, RepoStatus};

use crate::app::{App, Flash, Mode, Panel};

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

    match &app.status {
        Some(status) if status.is_clean() => draw_clean(frame, body),
        Some(_) => draw_files(frame, body, app),
        None => frame.render_widget(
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
        Some(status) => vec![branch_line(status), remote_line(status)],
        None => vec![Line::from("…")],
    };
    lines.push(match &app.last_action {
        Some(action) => Line::from(vec![
            Span::raw("Dernière action : "),
            action.clone().italic(),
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
        let short = branch.oid.as_deref().map(|o| &o[..o.len().min(7)]).unwrap_or("?");
        spans.push(format!("aucune (HEAD détachée sur {short})").yellow().bold());
    } else {
        spans.push(branch.head.clone().green().bold());
    }

    if branch.oid.is_none() {
        spans.push("  (aucun commit pour l'instant)".dark_gray());
    }

    let conflicts = status.conflicts().count();
    if conflicts > 0 {
        spans.push(format!("   ⚠ {conflicts} fichier(s) en conflit").red().bold());
    }
    Line::from(spans)
}

fn remote_line(status: &RepoStatus) -> Line<'static> {
    let branch = &status.branch;
    let Some(upstream) = &branch.upstream else {
        return Line::from("Distant : aucune branche distante suivie".dark_gray());
    };

    let mut spans = vec![Span::raw("Distant : "), upstream.clone().cyan(), Span::raw("   ")];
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
        Paragraph::new(text).wrap(Wrap { trim: true }).block(Block::bordered()),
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
        render_panel(frame, area, title, color, items, focused.then_some(selected));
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
        Span::styled(format!("  {}", change.label()), Style::new().fg(Color::DarkGray)),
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
        .title(Span::styled(title, Style::new().fg(color).add_modifier(Modifier::BOLD)))
        .border_style(border)
        .border_type(if focused {
            ratatui::widgets::BorderType::Thick
        } else {
            ratatui::widgets::BorderType::Plain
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

    let mut hints = Vec::new();
    for (key, label) in [
        ("␣", "indexer/retirer"),
        ("a", "tout indexer"),
        ("c", "commit"),
        ("u", "annuler"),
        ("⇥", "panneau"),
        ("r", "rafraîchir"),
        ("q", "quitter"),
    ] {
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
    frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), area);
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
        Line::from(vec![" o ".black().on_gray(), " oui   ".into(), " n ".black().on_gray(), " non".into()]),
    ];
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }).block(block), area);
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
        let ok = Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success();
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
        assert!(app.last_action.as_deref() == Some("Commit « Mon commit »"));

        // u : annuler, avec confirmation
        press(&mut app, KeyCode::Char('u'));
        let screen = render(&app, 120, 20);
        println!("--- Confirmation d'annulation ---\n{screen}");
        assert!(screen.contains("Annuler ?"));
        press(&mut app, KeyCode::Char('o'));
        let screen = render(&app, 120, 20);
        println!("--- Après annulation ---\n{screen}");
        assert!(screen.contains("Prêts à commit (1)"), "a.txt est de nouveau prêt à commit");

        // Écran étroit : les panneaux s'empilent.
        println!("--- Écran étroit ---\n{}", render(&app, 60, 24));

        std::fs::remove_dir_all(dir).ok();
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
