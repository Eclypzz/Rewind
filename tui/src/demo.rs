//! Démo animée du README (`docs/demo.svg`), générée par le code.
//!
//! Un scénario pilote rewind sur un bac à sable (un vrai dépôt temporaire) ; chaque
//! étape vérifie que l'écran montre bien ce que dit sa légende, et l'écran est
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
    use std::path::Path;

    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use ratatui::Terminal;
    use rewind_core::{create_sandbox, Repo, SANDBOX_TEST_COMMAND};

    use super::*;
    use crate::app::{App, MenuItem, Mode, Panel, TimelineTab};

    const WIDTH: u16 = 104;
    const HEIGHT: u16 = 26;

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

    /// L'écran actuel en texte, pour vérifier ce qu'il affiche avant de le capturer.
    fn screen(app: &App) -> String {
        let frame = capture(app, "", 0.0);
        let area = frame.buffer.area;
        let mut text = String::new();
        for y in 0..area.height {
            for x in 0..area.width {
                text.push_str(frame.buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    /// Capture l'écran, après avoir vérifié qu'il montre bien `expected` :
    /// la démo ne peut pas montrer autre chose que ce qu'elle annonce.
    fn step(frames: &mut Vec<DemoFrame>, app: &App, expected: &str, caption: &str, seconds: f32) {
        let text = screen(app);
        assert!(
            text.contains(expected),
            "étape « {caption} » : « {expected} » absent de l'écran\n{text}"
        );
        frames.push(capture(app, caption, seconds));
    }

    /// Dans le menu d'une branche ouvert, choisit une entrée par son nom.
    fn choose(app: &mut App, item: MenuItem) {
        let Mode::BranchMenu { items, .. } = &app.mode else {
            panic!("aucun menu de branche ouvert");
        };
        let index = items.iter().position(|i| *i == item).unwrap();
        for _ in 0..index {
            press(app, KeyCode::Down);
        }
        press(app, KeyCode::Enter);
    }

    /// Génère `docs/demo.svg` sur le bac à sable. Ignoré par défaut : ce n'est pas
    /// un test, c'est un outil.
    #[test]
    #[ignore]
    fn generer_la_demo() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let parent = std::env::temp_dir().join(format!("rewind-demo-{nanos}"));
        std::fs::create_dir_all(&parent).unwrap();
        let dir = create_sandbox(&parent).unwrap();
        let mut app = App::new(Repo::discover(&dir).unwrap());
        let mut frames = Vec::new();

        // 1. Le HUD et un commit.
        step(
            &mut frames,
            &app,
            "Modifiés (1)",
            "rewind : l'état de ton projet Git en un coup d'œil",
            3.5,
        );
        press(&mut app, KeyCode::Char(' '));
        step(
            &mut frames,
            &app,
            "Prêts à commit (1)",
            "Espace : prépare un fichier pour le commit. Chaque action est annulable.",
            3.0,
        );
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "Message d'accueil chaleureux");
        step(
            &mut frames,
            &app,
            "Message d'accueil chaleureux",
            "c : écris le message du commit",
            2.5,
        );
        press(&mut app, KeyCode::Enter);
        step(
            &mut frames,
            &app,
            "Message d'accueil chaleureux",
            "Commit fait. La touche u l'annulerait.",
            2.5,
        );

        // 2. Un commit effacé hors de rewind, retrouvé dans l'historique Git.
        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::Tab);
        step(
            &mut frames,
            &app,
            "⚠ perdu",
            "Un commit effacé par un « reset --hard » ? rewind le retrouve.",
            4.0,
        );
        app.timeline_tab = TimelineTab::Actions;
        press(&mut app, KeyCode::Esc);

        // 3. La carte du projet, puis une fusion en conflit, résolue sans peur.
        press(&mut app, KeyCode::Char('b'));
        step(
            &mut frames,
            &app,
            "connexion-google",
            "b : la carte du projet, ses fonctionnalités et leurs versions",
            4.0,
        );
        app.tree_selected = app
            .tree
            .iter()
            .position(|n| n.branch.name == "couleurs")
            .unwrap();
        press(&mut app, KeyCode::Enter);
        choose(&mut app, MenuItem::Merge);
        step(
            &mut frames,
            &app,
            "conflit",
            "Fusionner ? L'aperçu annonce les conflits, sans rien toucher.",
            4.0,
        );
        press(&mut app, KeyCode::Char('o'));
        step(
            &mut frames,
            &app,
            "Leur version (couleurs)",
            "Les deux versions côte à côte : m garde la mienne, l la leur",
            4.5,
        );
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('t'));
        step(
            &mut frames,
            &app,
            "Fusionner couleurs dans main",
            "Fusion terminée. Un seul u l'annulerait tout entière.",
            3.0,
        );

        // 4. Le commit qui a cassé le panier, trouvé tout seul.
        press(&mut app, KeyCode::Char('b'));
        app.tree_selected = app.tree.iter().position(|n| n.branch.is_current).unwrap();
        press(&mut app, KeyCode::Enter);
        choose(&mut app, MenuItem::Bisect);
        let Mode::PickGood { versions, .. } = &app.mode else {
            panic!("choix de la bonne version attendu");
        };
        let good = versions
            .iter()
            .position(|v| v.subject == "Calcul du panier")
            .unwrap();
        for _ in 0..good {
            press(&mut app, KeyCode::Down);
        }
        step(
            &mut frames,
            &app,
            "Quelle est la dernière version qui marchait ?",
            "Le panier calcule faux ? Choisis la dernière version qui marchait…",
            3.5,
        );
        press(&mut app, KeyCode::Enter);
        step(
            &mut frames,
            &app,
            "est-ce que ça marche ?",
            "… rewind coupe les suspects en deux à chaque essai",
            3.5,
        );
        press(&mut app, KeyCode::Char('a'));
        for _ in 0.."cargo test".len() {
            press(&mut app, KeyCode::Backspace);
        }
        type_text(&mut app, SANDBOX_TEST_COMMAND);
        step(
            &mut frames,
            &app,
            "total = prix",
            "a : ou il lance tes tests sur chaque version, tout seul",
            3.0,
        );
        press(&mut app, KeyCode::Enter);
        app.run_pending();
        step(
            &mut frames,
            &app,
            "Optimisation du calcul du panier",
            "Coupable trouvé, et tu es revenu à ton point de départ.",
            4.0,
        );
        press(&mut app, KeyCode::Enter);

        // 5. La barre de temps d'un fichier.
        write(
            &dir,
            "panier.js",
            "// Calcul du panier (à corriger)\ntotal = prix + quantite\n",
        );
        app.flash = None;
        app.refresh();
        app.focus = Panel::Unstaged;
        app.selected = [0; 3];
        press(&mut app, KeyCode::Char('v'));
        step(
            &mut frames,
            &app,
            "Historique de panier.js",
            "v : toutes les versions d'un fichier, sur une barre de temps",
            3.5,
        );
        press(&mut app, KeyCode::Left);
        step(
            &mut frames,
            &app,
            "Calcul du panier",
            "← → pour voyager ; Entrée remet le fichier à cette version",
            3.5,
        );
        press(&mut app, KeyCode::Esc);

        // 6. La chronologie : tout ce qui a été fait, annulable.
        press(&mut app, KeyCode::Char('t'));
        step(
            &mut frames,
            &app,
            "Fusionner couleurs dans main",
            "t : la chronologie. Reviens juste avant n'importe quelle action.",
            4.0,
        );

        let svg = render_svg(&frames);
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/demo.svg");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, svg).unwrap();
        println!("Démo écrite : {}", path.display());

        std::fs::remove_dir_all(parent).ok();
    }
}
