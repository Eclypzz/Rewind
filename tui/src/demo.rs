//! Démo animée du README (`docs/demo.svg`), générée par le code.
//!
//! Un scénario pilote rewind sur un vrai dépôt temporaire ; chaque écran est
//! dessiné dans un terminal virtuel, puis toutes les images sont assemblées en un
//! SVG animé (comme un GIF, mais net à toutes les tailles et très léger).
//!
//! Pour régénérer la démo après un changement de l'interface :
//! `cargo test -p rewind -- --ignored generer_la_demo`

use std::fmt::Write;

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

/// Une image de la démo : l'écran, une légende, et sa durée d'affichage.
pub struct DemoFrame {
    pub buffer: Buffer,
    pub caption: String,
    pub seconds: f32,
}

/// Largeur d'une colonne et hauteur d'une ligne du terminal, en pixels.
const CELL_WIDTH: f32 = 8.4;
const LINE_HEIGHT: f32 = 18.0;
const PADDING: f32 = 14.0;
const CAPTION_HEIGHT: f32 = 40.0;

const BACKGROUND: &str = "#1e1e2e";
const FOREGROUND: &str = "#cdd6f4";

/// Assemble les images en un SVG animé qui tourne en boucle.
pub fn render_svg(frames: &[DemoFrame]) -> String {
    let area = frames[0].buffer.area;
    let width = area.width as f32 * CELL_WIDTH + 2.0 * PADDING;
    let screen_height = area.height as f32 * LINE_HEIGHT + 2.0 * PADDING;
    let height = screen_height + CAPTION_HEIGHT;
    let total: f32 = frames.iter().map(|f| f.seconds).sum();

    let mut svg = String::new();
    let _ = write!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#
    );

    // Chaque image n'est visible que pendant sa tranche de temps.
    svg.push_str("<style>");
    svg.push_str(
        ".t{font-family:'Cascadia Mono',Consolas,'DejaVu Sans Mono',Menlo,monospace;\
         font-size:14px;white-space:pre}\
         .c{font-family:-apple-system,'Segoe UI',Helvetica,Arial,sans-serif;font-size:16px}\
         .f{visibility:hidden;animation-iteration-count:infinite;animation-timing-function:step-end}",
    );
    let mut start = 0.0;
    for (i, frame) in frames.iter().enumerate() {
        let from = start / total * 100.0;
        let to = (start + frame.seconds) / total * 100.0;
        let _ = write!(svg, "@keyframes k{i}{{");
        if i == 0 {
            svg.push_str("0%{visibility:visible}");
        } else {
            let _ = write!(
                svg,
                "0%{{visibility:hidden}}{from:.3}%{{visibility:visible}}"
            );
        }
        let _ = write!(
            svg,
            "{to:.3}%{{visibility:hidden}}100%{{visibility:hidden}}}}"
        );
        let _ = write!(
            svg,
            "#f{i}{{animation-name:k{i};animation-duration:{total}s}}"
        );
        start += frame.seconds;
    }
    svg.push_str("</style>");

    let _ = write!(
        svg,
        r#"<rect width="{width}" height="{height}" rx="10" fill="{BACKGROUND}"/>"#
    );

    for (i, frame) in frames.iter().enumerate() {
        let _ = write!(svg, r#"<g id="f{i}" class="f">"#);
        render_buffer(&mut svg, &frame.buffer);
        let _ = write!(
            svg,
            r##"<rect x="0" y="{screen_height}" width="{width}" height="{CAPTION_HEIGHT}" fill="#11111b"/><text class="c" x="{}" y="{}" fill="#f9e2af" text-anchor="middle">{}</text>"##,
            width / 2.0,
            screen_height + 26.0,
            escape(&frame.caption)
        );
        svg.push_str("</g>");
    }

    svg.push_str("</svg>\n");
    svg
}

/// Style d'une case : ce qui décide si deux cases voisines vont dans le même morceau.
#[derive(Clone, Copy, PartialEq)]
struct CellStyle {
    fg: Color,
    bg: Color,
    modifier: Modifier,
}

/// Dessine un écran : fonds colorés, puis texte, découpé en morceaux de même style.
fn render_buffer(svg: &mut String, buffer: &Buffer) {
    let area = buffer.area;
    for y in 0..area.height {
        // Morceaux de la ligne : (colonne de départ, nombre de cases, style, texte).
        let mut runs: Vec<(u16, u16, CellStyle, String)> = Vec::new();
        for x in 0..area.width {
            let cell = &buffer[(x, y)];
            let style = CellStyle {
                fg: cell.fg,
                bg: cell.bg,
                modifier: cell.modifier,
            };
            match runs.last_mut() {
                Some((_, cells, last, text)) if *last == style => {
                    *cells += 1;
                    text.push_str(cell.symbol());
                }
                _ => runs.push((x, 1, style, cell.symbol().to_string())),
            }
        }

        let top = PADDING + y as f32 * LINE_HEIGHT;
        for (x, cells, style, text) in runs {
            let left = PADDING + x as f32 * CELL_WIDTH;
            let run_width = cells as f32 * CELL_WIDTH;
            let reversed = style.modifier.contains(Modifier::REVERSED);
            let (fg, bg) = if reversed {
                (color(style.bg, BACKGROUND), color(style.fg, FOREGROUND))
            } else {
                (color(style.fg, FOREGROUND), color(style.bg, BACKGROUND))
            };
            if bg != BACKGROUND {
                let _ = write!(
                    svg,
                    r#"<rect x="{left}" y="{top}" width="{run_width}" height="{LINE_HEIGHT}" fill="{bg}"/>"#
                );
            }
            if text.trim().is_empty() {
                continue;
            }
            let weight = if style.modifier.contains(Modifier::BOLD) {
                r#" font-weight="bold""#
            } else {
                ""
            };
            let italic = if style.modifier.contains(Modifier::ITALIC) {
                r#" font-style="italic""#
            } else {
                ""
            };
            // `textLength` force la largeur exacte : les colonnes restent alignées
            // quelle que soit la police disponible chez la personne qui regarde.
            let _ = write!(
                svg,
                r#"<text class="t" x="{left}" y="{}" fill="{fg}"{weight}{italic} textLength="{run_width}" lengthAdjust="spacingAndGlyphs">{}</text>"#,
                top + 13.5,
                escape(&text)
            );
        }
    }
}

/// Couleurs du terminal → couleurs SVG (palette sombre et lisible).
fn color(color: Color, default: &'static str) -> &'static str {
    match color {
        Color::Black => "#11111b",
        Color::Red | Color::LightRed => "#f38ba8",
        Color::Green | Color::LightGreen => "#a6e3a1",
        Color::Yellow | Color::LightYellow => "#f9e2af",
        Color::Blue | Color::LightBlue => "#89b4fa",
        Color::Magenta | Color::LightMagenta => "#cba6f7",
        Color::Cyan | Color::LightCyan => "#89dceb",
        Color::Gray => "#bac2de",
        Color::DarkGray => "#7f849c",
        Color::White => "#ffffff",
        _ => default,
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use ratatui::Terminal;
    use rewind_core::Repo;

    use super::*;
    use crate::app::App;

    const WIDTH: u16 = 104;
    const HEIGHT: u16 = 26;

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

    fn write(dir: &Path, file: &str, content: &str) {
        std::fs::write(dir.join(file), content).unwrap();
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::from(code));
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    fn capture(app: &App, caption: &str, seconds: f32) -> DemoFrame {
        let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
        terminal.draw(|frame| crate::ui::draw(frame, app)).unwrap();
        DemoFrame {
            buffer: terminal.backend().buffer().clone(),
            caption: caption.to_string(),
            seconds,
        }
    }

    /// Un petit site web, avec du travail en cours.
    fn demo_project() -> (PathBuf, PathBuf) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let parent = std::env::temp_dir().join(format!("rewind-demo-{nanos}"));
        let dir = parent.join("mon-site");
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "user.name", "Démo"]);
        git(&dir, &["config", "user.email", "demo@example.com"]);
        git(&dir, &["config", "commit.gpgsign", "false"]);
        write(&dir, "index.html", "<h1>Bienvenue</h1>");
        write(&dir, "style.css", "h1 { color: black; }");
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "Page d'accueil"]);
        write(&dir, "style.css", "h1 { color: teal; }");
        write(&dir, "contact.html", "<form></form>");
        (parent, dir)
    }

    /// Génère `docs/demo.svg`. Ignoré par défaut : ce n'est pas un test, c'est un outil.
    #[test]
    #[ignore]
    fn generer_la_demo() {
        let (parent, dir) = demo_project();
        let mut app = App::new(Repo::discover(&dir).unwrap());
        let mut frames = Vec::new();

        frames.push(capture(
            &app,
            "rewind : l'état de ton projet Git en un coup d'œil",
            3.5,
        ));

        press(&mut app, KeyCode::Char(' '));
        frames.push(capture(
            &app,
            "Espace : prépare un fichier pour le commit. Chaque action est annulable.",
            3.0,
        ));

        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "Nouvelle couleur des titres");
        frames.push(capture(&app, "c : écris le message du commit", 3.0));
        press(&mut app, KeyCode::Enter);
        frames.push(capture(&app, "Commit fait. La touche u l'annulerait.", 2.5));

        // L'accident, tapé dans un autre terminal.
        git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
        app.refresh();
        frames.push(capture(
            &app,
            "Oups : un « git reset --hard » tapé ailleurs vient d'effacer le commit…",
            3.5,
        ));

        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::Tab);
        frames.push(capture(
            &app,
            "… mais rewind le retrouve dans l'historique Git",
            3.5,
        ));

        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        frames.push(capture(
            &app,
            "Un aperçu de ce qui va changer, avant de confirmer",
            4.0,
        ));

        press(&mut app, KeyCode::Char('o'));
        press(&mut app, KeyCode::Tab);
        frames.push(capture(
            &app,
            "Commit récupéré. Et ce retour en arrière est lui-même annulable.",
            3.5,
        ));

        // La carte du projet : des fonctionnalités et leurs versions.
        app.repo.create_branch("connexion", "main").unwrap();
        app.repo
            .create_branch("connexion-google", "connexion")
            .unwrap();
        app.repo.create_branch("panier", "main").unwrap();
        app.repo.switch_branch("connexion").unwrap();
        for (file, message) in [
            ("login.html", "Formulaire de connexion"),
            ("login.js", "Vérification du mot de passe"),
        ] {
            write(&dir, file, message);
            git(&dir, &["add", file]);
            git(&dir, &["commit", "-q", "-m", message]);
        }
        // Ces changements sont faits sans passer par les touches : on rafraîchit l'écran.
        app.flash = None;
        app.refresh();
        press(&mut app, KeyCode::Char('b'));
        frames.push(capture(
            &app,
            "b : la carte du projet, ses fonctionnalités et leurs versions",
            4.0,
        ));

        press(&mut app, KeyCode::Enter);
        frames.push(capture(
            &app,
            "Entrée ou clic droit : toutes les actions d'une branche",
            3.5,
        ));

        let svg = render_svg(&frames);
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/demo.svg");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, svg).unwrap();
        println!("Démo écrite : {}", path.display());

        std::fs::remove_dir_all(parent).ok();
    }
}
