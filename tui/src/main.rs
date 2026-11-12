//! Point d'entrée de rewind.
//!
//! ```text
//! rewind                 le dépôt du dossier courant (sinon, l'écran de choix)
//! rewind <dossier>       le dépôt de ce dossier
//! rewind --bac-a-sable   un faux projet pour tout essayer sans risque
//! rewind watch [...]     la protection continue, sans le HUD (voir `watch.rs`)
//! rewind --aide          l'aide
//! ```

mod app;
#[cfg(test)]
mod demo;
mod picker;
mod ui;
mod watch;

use std::env;
use std::io::stdout;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use ratatui::DefaultTerminal;
use rewind_core::{GitError, RecentRepos, Repo};

use crate::app::{App, Flash};
use crate::picker::Picker;

const AIDE: &str = "rewind : un HUD Git où chaque action est annulable.

Utilisation :
  rewind                 ouvre le dépôt du dossier courant (sinon, propose les récents)
  rewind <dossier>       ouvre le dépôt de ce dossier
  rewind --bac-a-sable   crée un faux projet pour tout essayer sans risque
  rewind watch           protège le dépôt du dossier courant sans ouvrir le HUD :
                         sauvegarde du travail non commité toutes les 30 s
  rewind watch <dossiers…>   protège ces dépôts
  rewind watch --recents     protège tous les dépôts récents
  rewind --aide          affiche cette aide

Dans rewind : o pour ouvrir un autre dépôt, q pour quitter.";

/// Le premier écran : un dépôt à ouvrir directement, ou l'écran de choix.
enum Start {
    Repo(Repo, Option<String>),
    Picker(Option<String>),
}

fn main() -> ExitCode {
    let argument = env::args().nth(1);
    let start = match argument.as_deref() {
        Some("--aide" | "--help" | "-h") => {
            println!("{AIDE}");
            return ExitCode::SUCCESS;
        }
        Some("watch") => return start_watch(env::args().skip(2).collect()),
        Some("--bac-a-sable") => match picker::open_sandbox() {
            Ok((repo, message)) => Start::Repo(repo, message),
            Err(error) => {
                eprintln!("rewind : impossible de créer le bac à sable ({error})");
                return ExitCode::FAILURE;
            }
        },
        other => {
            let folder = match other {
                Some(path) => PathBuf::from(path),
                None => env::current_dir().unwrap_or_default(),
            };
            match Repo::discover(&folder) {
                Ok(repo) => Start::Repo(repo, None),
                // Git absent : rien à faire sans lui.
                Err(GitError::GitNotFound) => {
                    eprintln!("rewind : {}", GitError::GitNotFound);
                    return ExitCode::FAILURE;
                }
                // Pas un dépôt : on propose l'écran de choix, avec l'explication.
                Err(error) => Start::Picker(Some(error.to_string())),
            }
        }
    };

    // `ratatui::init()` passe le terminal en mode plein écran ;
    // `restore()` le remet dans son état normal, même si l'application a échoué.
    let mut terminal = ratatui::init();
    // On demande aussi au terminal de nous envoyer la souris (clics, molette).
    // Si le terminal ne le permet pas, rewind reste utilisable au clavier.
    let _ = execute!(stdout(), EnableMouseCapture);
    let result = session(&mut terminal, start);
    let _ = execute!(stdout(), DisableMouseCapture);
    ratatui::restore();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rewind : erreur du terminal ({e})");
            ExitCode::FAILURE
        }
    }
}

/// `rewind watch [dossiers…]` ou `rewind watch --recents` : trouve les dépôts à
/// protéger, puis surveille jusqu'à `Ctrl+C`. Pas de HUD : de simples lignes de texte.
fn start_watch(arguments: Vec<String>) -> ExitCode {
    let folders: Vec<PathBuf> = if arguments.iter().any(|a| a == "--recents") {
        RecentRepos::default_dir()
            .map(|dir| RecentRepos::load(&dir).list())
            .unwrap_or_default()
    } else if arguments.is_empty() {
        vec![env::current_dir().unwrap_or_default()]
    } else {
        arguments.iter().map(PathBuf::from).collect()
    };

    let mut repos = Vec::new();
    for folder in &folders {
        match Repo::discover(folder) {
            Ok(repo) => repos.push(repo),
            // Un dossier qui n'est pas un dépôt est signalé, les autres sont protégés.
            Err(error) => eprintln!("rewind watch : {} ignoré ({error})", folder.display()),
        }
    }
    if repos.is_empty() {
        eprintln!("rewind watch : aucun dépôt à protéger. Essaie `rewind watch <dossier>`.");
        return ExitCode::FAILURE;
    }
    watch::Watcher::new(repos, rewind_core::default_backup_dir()).run(app::unix_now)
}

/// Enchaîne les dépôts : choix (si besoin), travail, et retour au choix avec `o`.
fn session(terminal: &mut DefaultTerminal, start: Start) -> std::io::Result<()> {
    let mut recents = RecentRepos::default_dir().map(|dir| RecentRepos::load(&dir));
    let mut next = start;
    loop {
        let (repo, message) = match next {
            Start::Repo(repo, message) => (repo, message),
            Start::Picker(message) => {
                let list = recents.as_ref().map(|r| r.list()).unwrap_or_default();
                match picker::run(terminal, Picker::new(list, message))? {
                    Some(opened) => opened,
                    None => return Ok(()),
                }
            }
        };

        // On retient le dépôt (une erreur ici n'empêche pas de travailler).
        if let Some(recents) = &mut recents {
            let _ = recents.remember(repo.root());
        }

        let mut app = App::new(repo);
        if let Some(message) = message {
            app.flash = Some(Flash::Success(message));
        }
        run(terminal, &mut app)?;
        if !app.open_other {
            return Ok(());
        }
        next = Start::Picker(None);
    }
}

/// Boucle principale : dessiner, lire le clavier, recommencer.
fn run(terminal: &mut DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    while !app.should_quit {
        terminal.draw(|frame| ui::draw(frame, app))?;
        // Une opération longue demandée : l'écran affiche déjà « en cours… », on la lance.
        if app.pending.is_some() {
            app.run_pending();
            continue;
        }

        // On attend une touche au maximum 250 ms, puis on redessine quand même :
        // ça permet le rafraîchissement automatique.
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                // Sous Windows, chaque touche envoie "appui" ET "relâchement" : on ne garde que l'appui.
                Event::Key(key) if key.kind == KeyEventKind::Press => app.on_key(key),
                Event::Mouse(mouse) => app.on_mouse(mouse),
                _ => {}
            }
        }

        app.tick();
    }
    Ok(())
}
