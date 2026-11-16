//! Les actions proposées par rewind.
//!
//! Règle d'or : chaque action passe par `perform`, qui prend un snapshot AVANT
//! d'agir et l'inscrit dans le journal. Toute action peut donc être annulée.

use crate::git::{GitError, Repo};
use crate::journal::JournalEntry;
use crate::remote::PULL_PREFIX;
use crate::status::FileEntry;

impl Repo {
    /// Prépare un fichier pour le prochain commit (`git add`).
    pub fn stage(&self, file: &FileEntry) -> Result<String, GitError> {
        self.perform(format!("Indexer {}", file.path), |repo| {
            repo.run(&["add", "--", &file.path]).map(drop)
        })
    }

    /// Retire un fichier du prochain commit, sans perdre ses modifications.
    pub fn unstage(&self, file: &FileEntry) -> Result<String, GitError> {
        // Pour un fichier renommé, il faut aussi traiter l'ancien chemin.
        let mut paths = vec![file.path.as_str()];
        if let Some(orig) = &file.orig_path {
            paths.push(orig);
        }

        self.perform(format!("Retirer {} du commit", file.path), |repo| {
            let has_commits = repo.run(&["rev-parse", "-q", "--verify", "HEAD"]).is_ok();
            let mut args = if has_commits {
                vec!["restore", "--staged", "--"]
            } else {
                // Sans aucun commit, `restore --staged` ne fonctionne pas encore.
                vec!["rm", "--cached", "-r", "-q", "--"]
            };
            args.extend(&paths);
            repo.run(&args).map(drop)
        })
    }

    /// Prépare tous les fichiers pour le prochain commit (`git add -A`).
    pub fn stage_all(&self) -> Result<String, GitError> {
        self.perform("Tout indexer".to_string(), |repo| {
            repo.run(&["add", "-A"]).map(drop)
        })
    }

    /// Crée un commit avec les fichiers indexés.
    pub fn commit(&self, message: &str) -> Result<String, GitError> {
        let message = message.trim();
        if message.is_empty() {
            return Err(GitError::Refused("Le message du commit est vide.".into()));
        }
        let title = message.lines().next().unwrap_or_default();
        self.perform(format!("Commit « {title} »"), |repo| {
            repo.run(&["commit", "-q", "-m", message]).map(drop)
        })
    }

    /// Annule la dernière action du journal.
    ///
    /// L'annulation est elle-même une action (avec son propre snapshot) :
    /// annuler deux fois de suite revient donc à rétablir.
    pub fn undo_last(&self) -> Result<String, GitError> {
        let last = self
            .last_action()?
            .ok_or_else(|| GitError::Refused("Rien à annuler pour l'instant.".into()))?;
        self.restore_entry(&last, format!("Annuler : {}", last.description))
    }

    /// Revient à l'état du dépôt juste AVANT l'action `entry` du journal.
    /// Toutes les actions qui ont suivi sont défaites d'un coup.
    pub fn rewind_to(&self, entry: &JournalEntry) -> Result<String, GitError> {
        self.restore_entry(entry, format!("Revenir avant : {}", entry.description))
    }

    fn restore_entry(&self, entry: &JournalEntry, description: String) -> Result<String, GitError> {
        let target = self.load_snapshot(&entry.snapshot)?;
        // Des commits déjà envoyés seraient retirés de la branche : on refuse, et
        // l'interface propose de les défaire par un commit inverse (voir `revert.rs`).
        // Exception : annuler la dernière récupération du distant (un pull, ou la
        // fusion du distant qu'un pull fait quand les deux côtés ont avancé). La
        // branche est alors seulement en retard, et un nouveau pull la remet à jour.
        let is_last = self
            .last_action()?
            .is_some_and(|last| last.snapshot == entry.snapshot);
        if !(is_last && self.integrates_upstream(&entry.description)) {
            let pushed = self.pushed_commits_removed_by(&target)?;
            if !pushed.is_empty() {
                return Err(GitError::AlreadyPushed(pushed));
            }
        }
        self.perform(description, |repo| repo.restore(&target))
    }

    /// Vrai si cette action du journal a récupéré le travail du distant dans la
    /// branche actuelle : « Récupérer origin/main dans main », ou « Fusionner
    /// origin/main dans main » (le pull quand les deux côtés ont avancé).
    fn integrates_upstream(&self, description: &str) -> bool {
        if description.starts_with(PULL_PREFIX) {
            return true;
        }
        let upstream = self
            .current_branch()
            .and_then(|branch| self.upstream_of(&branch));
        upstream
            .is_some_and(|upstream| description.starts_with(&format!("Fusionner {upstream} dans ")))
    }

    /// Exécute une action protégée : snapshot → action → journal.
    ///
    /// `impl FnOnce(&Repo) -> ...` : on reçoit une *closure* (une fonction
    /// anonyme), appelée une seule fois avec le dépôt.
    pub(crate) fn perform(
        &self,
        description: String,
        action: impl FnOnce(&Repo) -> Result<(), GitError>,
    ) -> Result<String, GitError> {
        self.ensure_no_operation_in_progress()?;
        let snapshot = self.snapshot(&description)?;

        if let Err(error) = action(self) {
            // L'action a échoué : rien n'a changé, le snapshot est inutile.
            self.drop_snapshot(&snapshot);
            return Err(error);
        }

        self.record(&snapshot, &description)?;
        Ok(description)
    }
}
