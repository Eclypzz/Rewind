//! `rewind watch` : la protection continue, même quand le HUD est fermé.
//!
//! Le HUD sauvegarde le travail non commité dans l'ombre de la branche toutes les
//! 30 secondes, mais seulement pendant qu'il est ouvert. `rewind watch` fait la
//! même chose en tâche de fond, pour un ou plusieurs dépôts, jusqu'à `Ctrl+C`.
//!
//! Tout le travail Git est déjà dans `core` (`Repo::protect`) : ce
//! module ne fait que la boucle et l'affichage.

use std::path::PathBuf;
use std::time::Duration;

use rewind_core::Repo;

/// Délai entre deux tours, comme dans le HUD.
pub const INTERVAL: Duration = Duration::from_secs(30);

/// Les dépôts surveillés.
pub struct Watcher {
    repos: Vec<Repo>,
    /// Où copier les sauvegardes hors du dépôt (`None` : pas de copie).
    backup: Option<PathBuf>,
}

impl Watcher {
    pub fn new(repos: Vec<Repo>, backup: Option<PathBuf>) -> Self {
        Watcher { repos, backup }
    }

    /// Un tour de surveillance : pour chaque dépôt, sauvegarde le travail s'il a
    /// changé, puis range la corbeille. Renvoie une ligne par chose à signaler
    /// (rien si aucun travail n'a changé).
    ///
    /// `now` : l'heure actuelle en secondes Unix, en paramètre pour les tests.
    pub fn tick(&self, now: u64) -> Vec<String> {
        let mut messages = Vec::new();
        for repo in &self.repos {
            // Un dépôt en erreur (supprimé, verrouillé…) ne doit pas arrêter les autres.
            // Sauvegarde, corbeille et copie hors du dépôt : voir `Repo::protect`.
            match repo.protect(now, self.backup.as_deref()) {
                Ok(Some(save)) => messages.push(format!(
                    "{} · {} : travail sauvegardé ({})",
                    repo.name(),
                    save.branch,
                    save.short
                )),
                Ok(None) => {}
                Err(error) => messages.push(format!("{} : ⚠ {error}", repo.name())),
            }
        }
        messages
    }

    /// Le message de démarrage : ce qui est surveillé, et comment arrêter.
    pub fn banner(&self) -> String {
        let names: Vec<String> = self.repos.iter().map(Repo::name).collect();
        format!(
            "rewind watch : je protège {} (sauvegarde toutes les {} s du travail non commité).\n\
             Ctrl+C pour arrêter.",
            names.join(", "),
            INTERVAL.as_secs()
        )
    }

    /// Surveille jusqu'à l'arrêt du programme (`Ctrl+C`).
    ///
    /// Arrêter au milieu d'un tour est sans danger : une sauvegarde n'est inscrite
    /// (`update-ref`) qu'une fois entièrement écrite.
    pub fn run(&self, now: impl Fn() -> u64) -> ! {
        println!("{}", self.banner());
        loop {
            for message in self.tick(now()) {
                println!("{message}");
            }
            std::thread::sleep(INTERVAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use rewind_core::create_sandbox;

    use super::*;

    fn sandbox(name: &str) -> Repo {
        let parent =
            std::env::temp_dir().join(format!("rewind-watch-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&parent).unwrap();
        Repo::discover(&create_sandbox(&parent).unwrap()).unwrap()
    }

    #[test]
    fn un_tour_sauvegarde_le_travail_en_cours_une_seule_fois() {
        let repo = sandbox("tour");
        // Une copie hors du dépôt dans un dossier temporaire (jamais celui de l'utilisateur).
        let backup =
            std::env::temp_dir().join(format!("rewind-watch-copies-{}", std::process::id()));
        let watcher = Watcher::new(vec![repo], Some(backup.clone()));

        // Le bac à sable a du travail non commité : il est sauvegardé.
        let messages = watcher.tick(crate::app::unix_now());
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(
            messages[0].contains("main : travail sauvegardé"),
            "{messages:?}"
        );
        let repo = &watcher.repos[0];
        assert_eq!(repo.shadow_saves("main", 10).unwrap().len(), 1);
        assert!(repo.backup_dir(&backup).exists(), "copiée hors du dépôt");

        // Rien n'a changé depuis : aucun nouveau message, aucune nouvelle sauvegarde.
        assert!(watcher.tick(crate::app::unix_now()).is_empty());
        assert_eq!(repo.shadow_saves("main", 10).unwrap().len(), 1);

        // Le travail change : nouvelle sauvegarde.
        std::fs::write(repo.root().join("idees.txt"), "- paiement en 3 fois\n").unwrap();
        assert_eq!(watcher.tick(crate::app::unix_now()).len(), 1);
        assert_eq!(repo.shadow_saves("main", 10).unwrap().len(), 2);
    }

    #[test]
    fn un_depot_disparu_n_arrete_pas_les_autres() {
        let gone = sandbox("disparu");
        let kept = sandbox("garde");
        // Le dossier est déplacé (comme supprimé, pour rewind). On ne le supprime pas
        // vraiment : sous Windows, les fichiers internes de Git sont en lecture seule.
        let moved = gone.root().with_extension("deplace");
        std::fs::rename(gone.root(), moved).unwrap();
        let watcher = Watcher::new(vec![gone, kept], None);

        let messages = watcher.tick(crate::app::unix_now());
        assert!(messages.iter().any(|m| m.contains('⚠')), "{messages:?}");
        assert!(
            messages.iter().any(|m| m.contains("travail sauvegardé")),
            "l'autre dépôt est quand même protégé : {messages:?}"
        );
    }

    #[test]
    fn le_message_de_demarrage_dit_quoi_et_comment_arreter() {
        let watcher = Watcher::new(vec![sandbox("banniere")], None);
        let banner = watcher.banner();
        assert!(banner.contains("rewind-bac-a-sable"), "{banner}");
        assert!(banner.contains("30 s"));
        assert!(banner.contains("Ctrl+C"));
    }
}
