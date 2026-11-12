//! Les animations : de petits mouvements fluides qui rendent l'interface agréable
//! (une page qui apparaît en fondu, un indicateur qui glisse, une bulle qui grossit
//! sous la souris).
//!
//! En « mode immédiat », il n'y a pas d'objets animés : à chaque image, on calcule
//! où en est l'animation (un nombre entre 0 et 1), et on dessine en conséquence.
//! Tant qu'elle n'est pas finie, on demande une nouvelle image.

use std::hash::Hash;

use eframe::egui::{self, Id};

/// Durée d'une apparition, en secondes.
pub const APPEAR: f32 = 0.22;
/// Durée d'une réaction au survol ou à la sélection, en secondes.
pub const REACT: f32 = 0.14;

/// Courbe « ease-out » : rapide au départ, douce à l'arrivée (ce qui paraît naturel).
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// Où en est l'apparition de `key` à l'emplacement `slot` : de 0 (invisible) à 1.
///
/// Quand la clé change (une autre page, un nouveau message…), l'animation repart
/// de zéro. `impl Hash` : n'importe quelle valeur qu'on sait « hacher » sert de clé
/// (une page, un texte…), sans avoir à la stocker.
pub fn appear(ctx: &egui::Context, slot: &str, key: impl Hash) -> f32 {
    let slot = Id::new(("apparition", slot));
    let key = Id::new(key);
    let now = ctx.input(|i| i.time);
    // La mémoire d'egui garde, pour chaque emplacement, (clé affichée, début).
    let start = ctx.data_mut(|data| {
        let entry = data.get_temp_mut_or_insert_with(slot, || (key, now));
        if entry.0 != key {
            *entry = (key, now);
        }
        entry.1
    });
    let t = ((now - start) as f32 / APPEAR).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    ease_out(t)
}

/// Une valeur qui suit `target` en douceur (la position d'un indicateur, par exemple).
pub fn follow(ctx: &egui::Context, id: impl Hash, target: f32) -> f32 {
    ctx.animate_value_with_time(Id::new(id), target, APPEAR)
}

/// 0 → 1 en douceur quand `on` devient vrai (survol, sélection), et inversement.
pub fn toggle(ctx: &egui::Context, id: Id, on: bool) -> f32 {
    ease_out(ctx.animate_bool_with_time(id, on, REACT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_courbe_part_de_zero_et_arrive_a_un() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!(ease_out(0.5) > 0.5, "plus rapide au début qu'à la fin");
    }

    #[test]
    fn une_nouvelle_cle_relance_l_apparition() {
        let ctx = egui::Context::default();
        let frame = |time: f64, key: &str| {
            let mut value = 0.0;
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| value = appear(ctx, "test", key));
            value
        };
        assert_eq!(frame(0.0, "page A"), 0.0, "tout juste apparue");
        assert_eq!(frame(1.0, "page A"), 1.0, "apparition finie");
        assert_eq!(frame(1.05, "page B"), 0.0, "une autre page repart de zéro");
        let middle = frame(1.05 + f64::from(APPEAR) / 2.0, "page B");
        assert!(middle > 0.0 && middle < 1.0, "en cours : {middle}");
    }
}
