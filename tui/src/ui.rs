//! Dessin de l'interface (le HUD).

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;
use rewind_core::{Change, FileEntry, RepoStatus};

use crate::app::App;

/// En dessous de cette largeur, les panneaux s'empilent verticalement.
const NARROW_WIDTH: u16 = 90;

pub fn draw(frame: &mut Frame, app: &App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(5),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    draw_header(frame, header, app);

    match &app.status {
        Some(status) if status.is_clean() => draw_clean(frame, body),
        Some(status) => draw_files(frame, body, status),
        None => frame.render_widget(
            Paragraph::new("Lecture du dépôt…").block(Block::bordered()),
            body,
        ),
    }

    draw_footer(frame, footer, app);
}

/// En-tête : nom du dépôt, branche, état par rapport au distant.
fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let title = Line::from(vec![
        " rewind ".bold().black().on_cyan(),
        format!(" {} ", app.repo.name()).bold(),
    ]);
    let block = Block::bordered().title(title);

    let lines = match &app.status {
        Some(status) => vec![branch_line(status), remote_line(status)],
        None => vec![Line::from("…")],
    };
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
fn draw_files(frame: &mut Frame, area: Rect, status: &RepoStatus) {
    let constraints = [Constraint::Ratio(1, 3); 3];
    let [staged, unstaged, untracked] = if area.width < NARROW_WIDTH {
        Layout::vertical(constraints).areas(area)
    } else {
        Layout::horizontal(constraints).areas(area)
    };

    let staged_items: Vec<_> = status.staged().map(|f| change_item(f, f.index)).collect();
    let unstaged_items: Vec<_> = status.unstaged().map(|f| change_item(f, f.worktree)).collect();
    let untracked_items: Vec<_> = status
        .untracked()
        .map(|f| ListItem::new(Line::from(vec!["? ".cyan(), Span::raw(f.path.clone())])))
        .collect();

    render_panel(frame, staged, "Prêts à commit", Color::Green, staged_items);
    render_panel(frame, unstaged, "Modifiés", Color::Yellow, unstaged_items);
    render_panel(frame, untracked, "Non suivis", Color::Cyan, untracked_items);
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

fn render_panel(frame: &mut Frame, area: Rect, title: &str, color: Color, items: Vec<ListItem>) {
    let title = format!(" {title} ({}) ", items.len());
    let block = Block::bordered()
        .title(Span::styled(title, Style::new().fg(color).add_modifier(Modifier::BOLD)))
        .border_style(Style::new().fg(if items.is_empty() { Color::DarkGray } else { color }));
    frame.render_widget(List::new(items).block(block), area);
}

/// Barre du bas : raccourcis clavier, ou erreur éventuelle.
fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    let line = match &app.error {
        Some(error) => Line::from(format!(" ⚠ {error}").red()),
        None => Line::from(vec![
            " r ".black().on_gray(),
            " rafraîchir   ".into(),
            " q ".black().on_gray(),
            " quitter".into(),
        ]),
    };
    frame.render_widget(Paragraph::new(line), area);
}
