//! Point d'entrée de rewind : `rewind [dossier]`.

mod app;
#[cfg(test)]
mod demo;
mod ui;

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
use rewind_core::Repo;

use crate::app::App;

fn main() -> ExitCode {
    // Dossier passé en argument, sinon le dossier courant.
    let start = match env::args().nth(1) {
        Some(path) => PathBuf::from(path),
        None => match env::current_dir() {
            Ok(dir) => dir,
            Err(e) => {
                eprintln!("rewind : impossible de lire le dossier courant ({e})");
                return ExitCode::FAILURE;
            }
        },
    };

    // On vérifie le dépôt AVANT d'ouvrir l'interface, pour afficher une erreur lisible.
    let repo = match Repo::discover(&start) {
        Ok(repo) => repo,
        Err(e) => {
            eprintln!("rewind : {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut app = App::new(repo);

    // `ratatui::init()` passe le terminal en mode plein écran ;
    // `restore()` le remet dans son état normal, même si l'application a échoué.
    let mut terminal = ratatui::init();
    // On demande aussi au terminal de nous envoyer la souris (clics, molette).
    // Si le terminal ne le permet pas, rewind reste utilisable au clavier.
    let _ = execute!(stdout(), EnableMouseCapture);
    let result = run(&mut terminal, &mut app);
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

/// Boucle principale : dessiner, lire le clavier, recommencer.
fn run(terminal: &mut DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    while !app.should_quit {
        terminal.draw(|frame| ui::draw(frame, app))?;
        // Une opération réseau demandée : l'écran affiche déjà « en cours… », on la lance.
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
