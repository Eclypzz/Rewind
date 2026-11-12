//! La résolution des conflits d'une fusion.

use super::*;

impl Workspace {
    // --- La résolution des conflits d'une fusion. ---

    /// Garde un côté entier pour un fichier en conflit.
    pub fn resolve_conflict(&mut self, path: &str, side: Side) {
        let path = path.to_string();
        self.run("Résolution du conflit", OnSuccess::Nothing, move |repo| {
            repo.resolve_conflict(&path, side)?;
            Ok(match side {
                Side::Ours => format!("{path} : ta version est gardée."),
                Side::Theirs => format!("{path} : leur version est gardée."),
            })
        });
    }

    /// Le fichier a été corrigé à la main dans un éditeur.
    pub fn mark_resolved(&mut self, path: &str) {
        let path = path.to_string();
        self.run("Vérification du fichier", OnSuccess::Nothing, move |repo| {
            repo.mark_resolved(&path)?;
            Ok(format!("{path} : ta correction est gardée."))
        });
    }

    /// Crée le commit de fusion, une fois tous les conflits résolus.
    pub fn merge_continue(&mut self) {
        self.run("Fin de la fusion", OnSuccess::Nothing, |repo| {
            repo.merge_continue()
        });
    }

    /// Abandonne la fusion : tout revient exactement comme avant.
    pub fn merge_abort(&mut self) {
        self.run("Abandon de la fusion", OnSuccess::Nothing, |repo| {
            repo.merge_abort()?;
            Ok("Fusion abandonnée : tout est revenu comme avant.".to_string())
        });
    }

    /// Ouvre un fichier du dépôt dans l'application prévue par le système
    /// (l'éditeur de texte, en général), pour le corriger à la main.
    pub fn open_file(&mut self, path: &str) {
        let full = self.repo.root().join(path);
        // Chaque système a sa commande « ouvrir avec l'application par défaut ».
        let program = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(error) = std::process::Command::new(program).arg(&full).spawn() {
            self.fail(GitError::Io(format!(
                "impossible d'ouvrir {} : {error}",
                full.display()
            )));
        }
    }
}
