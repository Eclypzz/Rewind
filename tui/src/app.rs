//! État de l'application et réaction aux touches.
//! Ce fichier ne dessine rien : c'est le rôle de `ui.rs`.

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use rewind_core::{FileEntry, GitError, JournalEntry, Repo, RepoStatus, RestorePreview};

/// Délai entre deux rafraîchissements automatiques.
const AUTO_REFRESH: Duration = Duration::from_secs(2);

/// Les trois panneaux de fichiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Staged,
    Unstaged,
    Untracked,
}

impl Panel {
    pub const ALL: [Panel; 3] = [Panel::Staged, Panel::Unstaged, Panel::Untracked];

    fn index(self) -> usize {
        // Position du panneau dans `ALL`.
        self as usize
    }

    fn next(self) -> Panel {
        Panel::ALL[(self.index() + 1) % 3]
    }

    fn previous(self) -> Panel {
        Panel::ALL[(self.index() + 2) % 3]
    }
}

/// L'écran affiché au centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Les trois panneaux de fichiers.
    Files,
    /// La liste de toutes les actions passées.
    Timeline,
}

/// Ce que l'utilisateur est en train de faire.
pub enum Mode {
    /// Navigation normale dans le HUD.
    Normal,
    /// Saisie du message de commit.
    Commit { message: String },
    /// Confirmation avant d'annuler la dernière action.
    ConfirmUndo { description: String },
    /// Confirmation avant de revenir à un point de la chronologie, avec l'aperçu.
    ConfirmRewind {
        entry: JournalEntry,
        /// Nombre d'actions qui seront défaites.
        steps: usize,
        preview: RestorePreview,
    },
}

/// Message temporaire affiché en bas de l'écran.
pub enum Flash {
    Success(String),
    Error(String),
}

pub struct App {
    pub repo: Repo,
    /// Dernier statut lu (`None` tant qu'aucune lecture n'a réussi).
    pub status: Option<RepoStatus>,
    /// Journal des actions, de la plus RÉCENTE à la plus ancienne.
    pub timeline: Vec<JournalEntry>,
    pub flash: Option<Flash>,
    pub mode: Mode,
    pub view: View,
    /// Panneau sélectionné.
    pub focus: Panel,
    /// Ligne sélectionnée dans chaque panneau.
    pub selected: [usize; 3],
    /// Ligne sélectionnée dans la chronologie.
    pub timeline_selected: usize,
    pub should_quit: bool,
    last_refresh: Instant,
}

impl App {
    pub fn new(repo: Repo) -> Self {
        let mut app = App {
            repo,
            status: None,
            timeline: Vec::new(),
            flash: None,
            mode: Mode::Normal,
            view: View::Files,
            focus: Panel::Unstaged,
            selected: [0; 3],
            timeline_selected: 0,
            should_quit: false,
            last_refresh: Instant::now(),
        };
        app.refresh();
        app
    }

    /// Description de la dernière action, s'il y en a une.
    pub fn last_action(&self) -> Option<&str> {
        self.timeline.first().map(|e| e.description.as_str())
    }

    /// Fichiers affichés dans un panneau.
    pub fn files(&self, panel: Panel) -> Vec<&FileEntry> {
        let Some(status) = &self.status else {
            return Vec::new();
        };
        match panel {
            Panel::Staged => status.staged().collect(),
            Panel::Unstaged => status.unstaged().collect(),
            Panel::Untracked => status.untracked().collect(),
        }
    }

    /// Relit l'état du dépôt et le journal.
    pub fn refresh(&mut self) {
        match self.repo.status() {
            Ok(status) => self.status = Some(status),
            // On garde l'ancien statut affiché et on signale l'erreur.
            Err(e) => self.flash = Some(Flash::Error(e.to_string())),
        }
        if let Ok(mut journal) = self.repo.journal() {
            journal.reverse();
            self.timeline = journal;
        }

        // Si des éléments ont disparu, la sélection ne doit pas dépasser la liste.
        for panel in Panel::ALL {
            let count = self.files(panel).len();
            let selected = &mut self.selected[panel.index()];
            *selected = (*selected).min(count.saturating_sub(1));
        }
        self.timeline_selected = self
            .timeline_selected
            .min(self.timeline.len().saturating_sub(1));
        self.last_refresh = Instant::now();
    }

    /// Appelé à chaque tour de boucle : rafraîchit si nécessaire.
    pub fn tick(&mut self) {
        if self.last_refresh.elapsed() >= AUTO_REFRESH {
            self.refresh();
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }
        // `std::mem::replace` sort le mode actuel pour pouvoir le modifier librement.
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => self.on_key_normal(key.code),
            Mode::Commit { message } => self.on_key_commit(key.code, message),
            mode @ (Mode::ConfirmUndo { .. } | Mode::ConfirmRewind { .. }) => {
                self.on_key_confirm(key.code, mode)
            }
        }
    }

    fn on_key_normal(&mut self, code: KeyCode) {
        // Touches communes aux deux vues.
        match code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                return;
            }
            KeyCode::Char('r') => {
                self.refresh();
                return;
            }
            KeyCode::Char('t') => {
                self.view = match self.view {
                    View::Files => View::Timeline,
                    View::Timeline => View::Files,
                };
                self.timeline_selected = 0;
                return;
            }
            KeyCode::Char('u') => {
                match self.last_action() {
                    Some(description) => {
                        self.mode = Mode::ConfirmUndo {
                            description: description.to_string(),
                        }
                    }
                    None => {
                        self.flash = Some(Flash::Error("Rien à annuler pour l'instant.".into()))
                    }
                }
                return;
            }
            _ => {}
        }

        match self.view {
            View::Files => self.on_key_files(code),
            View::Timeline => self.on_key_timeline(code),
        }
    }

    fn on_key_files(&mut self, code: KeyCode) {
        match code {
            KeyCode::Esc => self.should_quit = true,
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => self.focus = self.focus.next(),
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => {
                self.focus = self.focus.previous()
            }
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Char(' ') | KeyCode::Enter => self.toggle_selected(),
            KeyCode::Char('a') => {
                let result = self.repo.stage_all();
                self.after_action(result);
            }
            KeyCode::Char('c') => {
                if self.files(Panel::Staged).is_empty() {
                    self.flash = Some(Flash::Error(
                        "Rien n'est prêt à commit : indexe d'abord des fichiers (espace ou a)."
                            .into(),
                    ));
                } else {
                    self.mode = Mode::Commit {
                        message: String::new(),
                    };
                }
            }
            _ => {}
        }
    }

    fn on_key_timeline(&mut self, code: KeyCode) {
        let count = self.timeline.len();
        match code {
            KeyCode::Esc => self.view = View::Files,
            KeyCode::Down | KeyCode::Char('j') if count > 0 => {
                self.timeline_selected = (self.timeline_selected + 1).min(count - 1)
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.timeline_selected = self.timeline_selected.saturating_sub(1)
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.ask_rewind(),
            _ => {}
        }
    }

    /// Prépare l'aperçu et demande confirmation avant de revenir en arrière.
    fn ask_rewind(&mut self) {
        let Some(entry) = self.timeline.get(self.timeline_selected).cloned() else {
            return;
        };
        let preview = self
            .repo
            .load_snapshot(&entry.snapshot)
            .and_then(|snapshot| self.repo.preview_restore(&snapshot));
        match preview {
            Ok(preview) => {
                self.mode = Mode::ConfirmRewind {
                    entry,
                    steps: self.timeline_selected + 1,
                    preview,
                }
            }
            Err(error) => self.flash = Some(Flash::Error(error.to_string())),
        }
    }

    fn on_key_commit(&mut self, code: KeyCode, mut message: String) {
        match code {
            KeyCode::Esc => self.flash = Some(Flash::Success("Commit abandonné.".into())),
            KeyCode::Enter => {
                let result = self.repo.commit(&message);
                if result.is_err() {
                    // On garde la saisie pour pouvoir corriger.
                    self.mode = Mode::Commit { message };
                }
                self.after_action(result);
            }
            KeyCode::Backspace => {
                message.pop();
                self.mode = Mode::Commit { message };
            }
            KeyCode::Char(c) => {
                message.push(c);
                self.mode = Mode::Commit { message };
            }
            _ => self.mode = Mode::Commit { message },
        }
    }

    fn on_key_confirm(&mut self, code: KeyCode, mode: Mode) {
        match code {
            KeyCode::Char('o') | KeyCode::Char('y') | KeyCode::Enter => {
                let result = match &mode {
                    Mode::ConfirmRewind { entry, .. } => self.repo.rewind_to(entry),
                    _ => self.repo.undo_last(),
                };
                if result.is_ok() {
                    // Le retour en arrière vient d'apparaître en haut de la chronologie.
                    self.timeline_selected = 0;
                }
                self.after_action(result);
            }
            KeyCode::Char('n') | KeyCode::Esc => {}
            // Autre touche : on garde la fenêtre de confirmation ouverte.
            _ => self.mode = mode,
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let count = self.files(self.focus).len();
        if count == 0 {
            return;
        }
        let selected = &mut self.selected[self.focus.index()];
        *selected = (*selected as isize + delta).rem_euclid(count as isize) as usize;
    }

    /// Indexe ou retire du commit le fichier sélectionné, selon le panneau.
    fn toggle_selected(&mut self) {
        let index = self.selected[self.focus.index()];
        // `.cloned()` : on copie le fichier pour ne plus emprunter `self`.
        let Some(file) = self.files(self.focus).get(index).cloned().cloned() else {
            return;
        };
        let result = match self.focus {
            Panel::Staged => self.repo.unstage(&file),
            Panel::Unstaged | Panel::Untracked => self.repo.stage(&file),
        };
        self.after_action(result);
    }

    /// Affiche le résultat d'une action puis rafraîchit l'écran.
    fn after_action(&mut self, result: Result<String, GitError>) {
        self.flash = Some(match result {
            Ok(description) => Flash::Success(format!("✓ {description}   (u pour annuler)")),
            Err(error) => Flash::Error(error.to_string()),
        });
        self.refresh();
        self.focus_non_empty_panel();
    }

    /// Si le panneau actif s'est vidé, passe au suivant qui contient des fichiers.
    fn focus_non_empty_panel(&mut self) {
        if !self.files(self.focus).is_empty() {
            return;
        }
        let mut panel = self.focus;
        for _ in 0..2 {
            panel = panel.next();
            if !self.files(panel).is_empty() {
                self.focus = panel;
                return;
            }
        }
    }
}
