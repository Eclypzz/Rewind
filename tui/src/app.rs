//! État de l'application et réaction aux touches.
//! Ce fichier ne dessine rien : c'est le rôle de `ui.rs`.

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use rewind_core::{Repo, RepoStatus};

/// Délai entre deux rafraîchissements automatiques.
const AUTO_REFRESH: Duration = Duration::from_secs(2);

pub struct App {
    pub repo: Repo,
    /// Dernier statut lu (`None` tant qu'aucune lecture n'a réussi).
    pub status: Option<RepoStatus>,
    /// Dernière erreur à afficher dans la barre du bas.
    pub error: Option<String>,
    pub should_quit: bool,
    last_refresh: Instant,
}

impl App {
    pub fn new(repo: Repo) -> Self {
        let mut app = App {
            repo,
            status: None,
            error: None,
            should_quit: false,
            last_refresh: Instant::now(),
        };
        app.refresh();
        app
    }

    /// Relit l'état du dépôt.
    pub fn refresh(&mut self) {
        match self.repo.status() {
            Ok(status) => {
                self.status = Some(status);
                self.error = None;
            }
            // On garde l'ancien statut affiché et on signale l'erreur.
            Err(e) => self.error = Some(e.to_string()),
        }
        self.last_refresh = Instant::now();
    }

    /// Appelé à chaque tour de boucle : rafraîchit si nécessaire.
    pub fn tick(&mut self) {
        if self.last_refresh.elapsed() >= AUTO_REFRESH {
            self.refresh();
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.should_quit = true
            }
            KeyCode::Char('r') => self.refresh(),
            _ => {}
        }
    }
}
