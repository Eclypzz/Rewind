//! L'écran de choix du dépôt : affiché quand rewind est lancé hors d'un dépôt Git,
//! ou avec la touche `o` pour changer de projet.

use std::io;
use std::path::PathBuf;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};
use rewind_core::{create_sandbox, Repo};

/// Ce que l'utilisateur a choisi.
#[derive(Debug, Clone, PartialEq)]
pub enum PickerOutcome {
    /// Rien encore : on reste sur l'écran.
    Stay,
    Open(PathBuf),
    Sandbox,
    Quit,
}

pub struct Picker {
    recents: Vec<PathBuf>,
    selected: usize,
    /// Chemin en cours de saisie (`None` : on choisit dans la liste).
    typing: Option<String>,
    /// Message d'erreur à afficher (dossier qui n'est pas un dépôt, etc.).
    pub message: Option<String>,
}

impl Picker {
    pub fn new(recents: Vec<PathBuf>, message: Option<String>) -> Self {
        Picker {
            recents,
            selected: 0,
            typing: None,
            message,
        }
    }

    /// Nombre de lignes : les dépôts récents, puis « Bac à sable », puis « Autre dossier ».
    fn count(&self) -> usize {
        self.recents.len() + 2
    }

    pub fn on_key(&mut self, code: KeyCode) -> PickerOutcome {
        // Saisie d'un chemin.
        if let Some(text) = &mut self.typing {
            match code {
                KeyCode::Esc => self.typing = None,
                KeyCode::Enter => {
                    let path = PathBuf::from(text.trim().trim_matches('"'));
                    self.typing = None;
                    return PickerOutcome::Open(path);
                }
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::Char(c) => text.push(c),
                _ => {}
            }
            return PickerOutcome::Stay;
        }

        match code {
            KeyCode::Char('q') | KeyCode::Esc => PickerOutcome::Quit,
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = (self.selected + 1) % self.count();
                PickerOutcome::Stay
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = (self.selected + self.count() - 1) % self.count();
                PickerOutcome::Stay
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let recents = self.recents.len();
                if self.selected < recents {
                    PickerOutcome::Open(self.recents[self.selected].clone())
                } else if self.selected == recents {
                    PickerOutcome::Sandbox
                } else {
                    self.typing = Some(String::new());
                    PickerOutcome::Stay
                }
            }
            _ => PickerOutcome::Stay,
        }
    }

    pub fn draw(&self, frame: &mut Frame) {
        let screen = frame.area();
        let width = 90.min(screen.width);
        let height = (self.count() as u16 + 12).min(screen.height);
        let area = Rect {
            x: (screen.width - width) / 2,
            y: (screen.height - height) / 2,
            width,
            height,
        };
        let block = Block::bordered()
            .title(Line::from(vec![
                " rewind ".bold().black().on_cyan(),
                " Choisir un dépôt ".bold(),
            ]))
            .border_type(BorderType::Thick)
            .border_style(Style::new().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let mut top = vec![Line::from("Sur quel projet veux-tu travailler ?".bold())];
        if let Some(message) = &self.message {
            top.push(Line::from(format!("⚠ {message}").red()));
        } else {
            top.push(Line::default());
        }
        let top_height = top.len() as u16 + 1;
        frame.render_widget(
            Paragraph::new(top).wrap(Wrap { trim: true }),
            Rect {
                height: top_height,
                ..inner
            },
        );

        let mut items: Vec<ListItem> = self
            .recents
            .iter()
            .map(|path| {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                ListItem::new(Line::from(vec![
                    Span::styled(name, Style::new().add_modifier(Modifier::BOLD)),
                    format!("   {}", path.display()).dark_gray(),
                ]))
            })
            .collect();
        items.push(ListItem::new(Line::from(vec![
            "◆ Bac à sable".yellow().bold(),
            "   un faux projet pour tout essayer sans risque".dark_gray(),
        ])));
        items.push(ListItem::new(Line::from(vec![
            "… Ouvrir un autre dossier".bold(),
            "   taper son chemin".dark_gray(),
        ])));

        let list_area = Rect {
            y: inner.y + top_height,
            height: inner.height.saturating_sub(top_height + 3),
            ..inner
        };
        let list = List::new(items)
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
            .highlight_symbol("▶ ");
        let mut state = ListState::default().with_selected(Some(self.selected));
        frame.render_stateful_widget(list, list_area, &mut state);

        let bottom = match &self.typing {
            Some(text) => vec![
                Line::from(vec![
                    "Chemin du dossier : ".bold(),
                    Span::raw(text.clone()),
                    "█".cyan(),
                ]),
                Line::from("Entrée ouvrir · Échap revenir à la liste".dark_gray()),
            ],
            None => vec![Line::from(vec![
                " ↑↓ ".black().on_gray(),
                " choisir   ".into(),
                " Entrée ".black().on_gray(),
                " ouvrir   ".into(),
                " q ".black().on_gray(),
                " quitter".into(),
            ])],
        };
        frame.render_widget(
            Paragraph::new(bottom),
            Rect {
                y: inner.y + inner.height.saturating_sub(2),
                height: 2.min(inner.height),
                ..inner
            },
        );
    }
}

/// Affiche l'écran de choix jusqu'à ce qu'un dépôt soit ouvert (`Some`)
/// ou que l'utilisateur quitte (`None`). Renvoie aussi un message à afficher
/// dans rewind (par exemple l'emplacement du bac à sable).
pub fn run(
    terminal: &mut DefaultTerminal,
    mut picker: Picker,
) -> io::Result<Option<(Repo, Option<String>)>> {
    loop {
        terminal.draw(|frame| picker.draw(frame))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(None);
        }
        match picker.on_key(key.code) {
            PickerOutcome::Stay => {}
            PickerOutcome::Quit => return Ok(None),
            PickerOutcome::Open(path) => match Repo::discover(&path) {
                Ok(repo) => return Ok(Some((repo, None))),
                Err(error) => picker.message = Some(error.to_string()),
            },
            PickerOutcome::Sandbox => match open_sandbox() {
                Ok(opened) => return Ok(Some(opened)),
                Err(message) => picker.message = Some(message),
            },
        }
    }
}

/// Crée un bac à sable dans le dossier temporaire et l'ouvre.
pub fn open_sandbox() -> Result<(Repo, Option<String>), String> {
    let dir = create_sandbox(&std::env::temp_dir()).map_err(|e| e.to_string())?;
    let repo = Repo::discover(&dir).map_err(|e| e.to_string())?;
    let message = format!(
        "◆ Bac à sable créé dans {} : lis LISEZ-MOI.md pour savoir quoi essayer.",
        dir.display()
    );
    Ok((repo, Some(message)))
}

#[cfg(test)]
mod tests {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    use super::*;

    fn render(picker: &Picker) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal.draw(|frame| picker.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut screen = String::new();
        for y in 0..24 {
            for x in 0..100 {
                screen.push_str(buffer[(x, y)].symbol());
            }
            screen.push('\n');
        }
        screen
    }

    #[test]
    fn choisir_un_depot_recent_le_bac_a_sable_ou_un_chemin() {
        let recents = vec![PathBuf::from(r"C:\Projets\Van Site")];
        let mut picker = Picker::new(recents, Some("« C:\\Temp » n'est pas un dépôt Git.".into()));
        let screen = render(&picker);
        println!("{screen}");
        assert!(screen.contains("Sur quel projet veux-tu travailler ?"));
        assert!(screen.contains("n'est pas un dépôt Git"));
        assert!(screen.contains("Van Site"));
        assert!(screen.contains("Bac à sable"));

        assert_eq!(
            picker.on_key(KeyCode::Enter),
            PickerOutcome::Open(PathBuf::from(r"C:\Projets\Van Site"))
        );
        picker.on_key(KeyCode::Down);
        assert_eq!(picker.on_key(KeyCode::Enter), PickerOutcome::Sandbox);

        // « Ouvrir un autre dossier » : on tape le chemin (avec ou sans guillemets).
        picker.on_key(KeyCode::Down);
        assert_eq!(picker.on_key(KeyCode::Enter), PickerOutcome::Stay);
        for c in "\"D:\\code\\site\"".chars() {
            picker.on_key(KeyCode::Char(c));
        }
        assert!(render(&picker).contains("Chemin du dossier"));
        assert_eq!(
            picker.on_key(KeyCode::Enter),
            PickerOutcome::Open(PathBuf::from(r"D:\code\site"))
        );
        assert_eq!(picker.on_key(KeyCode::Char('q')), PickerOutcome::Quit);
    }
}
