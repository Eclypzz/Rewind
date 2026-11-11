//! rewind en vraie application : `rewind-gui [dossier]`.
//!
//! Même `core` que la version terminal : seule l'interface change.

// En version finale, pas de fenêtre de console noire derrière l'application (Windows).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod background;
#[cfg(test)]
mod screenshots;
mod state;
mod theme;
mod tree_layout;
mod views;

use std::path::PathBuf;

use eframe::egui;

use crate::state::{Chooser, Page, Screen};
use crate::views::ChooserAction;

struct RewindApp {
    screen: Screen,
}

/// Les options de lancement :
/// `rewind-gui [dossier] [--bac-a-sable] [--page fichiers|arbre|chronologie]`.
#[derive(Default)]
struct Options {
    folder: Option<PathBuf>,
    sandbox: bool,
    page: Option<Page>,
}

fn parse_options() -> Options {
    let mut options = Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bac-a-sable" => options.sandbox = true,
            "--page" => {
                options.page = match args.next().as_deref() {
                    Some("arbre") => Some(Page::Tree),
                    Some("chronologie") => Some(Page::Timeline),
                    _ => Some(Page::Files),
                }
            }
            path => options.folder = Some(PathBuf::from(path)),
        }
    }
    options
}

impl RewindApp {
    fn new(cc: &eframe::CreationContext<'_>, options: Options) -> Self {
        theme::apply(&cc.egui_ctx);
        let opened = if options.sandbox {
            Some(state::open_sandbox())
        } else {
            // Un dossier donné (ou le dossier courant) qui est un dépôt : on l'ouvre.
            options
                .folder
                .or_else(|| std::env::current_dir().ok())
                .map(|folder| state::open(&folder))
        };
        let screen = match opened {
            Some(Ok(mut workspace)) => {
                if let Some(page) = options.page {
                    workspace.page = page;
                }
                Screen::Workspace(Box::new(workspace))
            }
            Some(Err(error)) => chooser(Some(error)),
            None => chooser(None),
        };
        RewindApp { screen }
    }
}

fn chooser(error: Option<String>) -> Screen {
    Screen::Chooser(Chooser {
        recents: state::recents(),
        path: String::new(),
        error,
    })
}

// `eframe::App` : ce que la fenêtre appelle à chaque image.
impl eframe::App for RewindApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let next = match &mut self.screen {
            Screen::Chooser(chooser_state) => match views::chooser(ctx, chooser_state) {
                ChooserAction::None => None,
                ChooserAction::Open(path) => Some(match state::open(&path) {
                    Ok(workspace) => Screen::Workspace(Box::new(workspace)),
                    Err(error) => chooser(Some(error)),
                }),
                ChooserAction::Sandbox => Some(match state::open_sandbox() {
                    Ok(workspace) => Screen::Workspace(Box::new(workspace)),
                    Err(error) => chooser(Some(error)),
                }),
            },
            Screen::Workspace(workspace) => {
                workspace.tick();
                let change_repo = views::workspace(ctx, workspace);
                change_repo.then(|| chooser(None))
            }
        };
        if let Some(next) = next {
            self.screen = next;
        }
        // Se redessiner régulièrement, même sans geste : rafraîchissement et sauvegarde
        // auto. Pendant une relecture en arrière-plan, on repasse plus souvent pour
        // afficher son résultat dès qu'il arrive.
        let loading =
            matches!(&self.screen, Screen::Workspace(ws) if ws.is_loading() || ws.is_acting());
        let delay = if loading { 100 } else { 1000 };
        ctx.request_repaint_after(std::time::Duration::from_millis(delay));
    }
}

fn main() -> eframe::Result {
    let start = parse_options();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("rewind")
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "rewind",
        options,
        Box::new(|cc| Ok(Box::new(RewindApp::new(cc, start)))),
    )
}
