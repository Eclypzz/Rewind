//! La chronologie : historique Git, sauvegardes auto, corbeille.

use super::*;

/// Les onglets de la page Chronologie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimelineTab {
    /// Les actions faites avec rewind (annulables).
    Actions,
    /// Tous les déplacements de la branche, même hors de rewind (le reflog de Git).
    Git,
    /// Les sauvegardes automatiques de la branche actuelle (son ombre).
    Saves,
    /// Les ombres des branches supprimées.
    Trash,
}

/// Nombre d'entrées lues dans l'historique Git.
const GIT_HISTORY_LIMIT: usize = 100;
/// Nombre de sauvegardes automatiques lues.
const SAVES_LIMIT: usize = 200;

/// Ce que montre un onglet de la chronologie (sauf les actions, déjà lues).
pub(super) enum TabData {
    Git(Vec<GitHistoryEntry>),
    Saves(Vec<ShadowSave>),
    /// La corbeille, et le nombre de sauvegardes retrouvées hors du dépôt.
    Trash(Vec<TrashEntry>, usize),
}

/// Lit le contenu d'un onglet ; `None` pour l'onglet des actions.
fn load_tab(
    repo: &Repo,
    tab: TimelineTab,
    backup: Option<&Path>,
) -> Result<Option<TabData>, GitError> {
    Ok(Some(match tab {
        TimelineTab::Actions => return Ok(None),
        TimelineTab::Git => TabData::Git(repo.git_history(GIT_HISTORY_LIMIT)?),
        TimelineTab::Saves => TabData::Saves(match repo.current_branch() {
            Some(branch) => repo.shadow_saves(&branch, SAVES_LIMIT)?,
            None => Vec::new(),
        }),
        TimelineTab::Trash => {
            let missing = match backup {
                Some(base) => repo.missing_backups(base)?.len(),
                None => 0,
            };
            TabData::Trash(repo.trash()?, missing)
        }
    }))
}

impl Workspace {
    // --- La chronologie : historique Git, sauvegardes auto, corbeille. ---

    /// Change d'onglet dans la chronologie ; son contenu arrive en arrière-plan.
    pub fn set_timeline_tab(&mut self, tab: TimelineTab) {
        self.timeline_tab = tab;
        // Lecture immédiate : elle remplace celle de l'onglet précédent, s'il y en avait une.
        self.start_tab_loading();
    }

    /// Relit l'onglet visible de la chronologie, sauf s'il est déjà en lecture.
    pub(super) fn load_timeline_tab(&mut self) {
        if !self.tab_loading.is_running() {
            self.start_tab_loading();
        }
    }

    fn start_tab_loading(&mut self) {
        if self.page != Page::Timeline {
            return;
        }
        let repo = self.repo.clone();
        let tab = self.timeline_tab;
        let backup = self.backup.clone();
        if tab != TimelineTab::Actions {
            self.tab_loading
                .start(move || load_tab(&repo, tab, backup.as_deref()));
        }
    }

    /// Récupère dans la corbeille les sauvegardes retrouvées hors du dépôt.
    pub fn import_backups(&mut self) {
        let Some(base) = self.backup.clone() else {
            return;
        };
        self.run(
            "Récupération des sauvegardes",
            OnSuccess::Nothing,
            move |repo| repo.import_backups(&base, unix_now()),
        );
    }

    /// Montre ce que changerait le retour de la branche sur ce commit.
    pub fn ask_reset(&mut self, entry: GitHistoryEntry) {
        match self.repo.preview_reset(&entry.commit) {
            Ok(preview) => self.dialog = Some(Dialog::Reset { entry, preview }),
            Err(error) => self.fail(error),
        }
    }

    /// Ramène la branche actuelle sur ce commit, fichiers compris (annulable).
    pub fn reset_to_commit(&mut self, commit: &str) {
        let commit = commit.to_string();
        self.run("Retour sur ce commit", OnSuccess::Nothing, move |repo| {
            repo.reset_to_commit(&commit)
        });
    }

    /// Montre ce que changerait la restauration d'une sauvegarde automatique.
    pub fn ask_restore_save(&mut self, save: ShadowSave) {
        match self.repo.preview_shadow(&save) {
            Ok(preview) => self.dialog = Some(Dialog::RestoreSave { save, preview }),
            Err(error) => self.fail(error),
        }
    }

    /// Remet tout le dossier comme dans la sauvegarde (annulable).
    pub fn restore_save(&mut self, save: &ShadowSave) {
        let save = save.clone();
        self.run(
            "Restauration de la sauvegarde",
            OnSuccess::Nothing,
            move |repo| repo.restore_shadow(&save),
        );
    }

    /// Remet un seul fichier comme dans la sauvegarde (annulable).
    pub fn restore_file_from_save(&mut self, save: &ShadowSave, path: &str) {
        let save = save.clone();
        let path = path.to_string();
        self.run("Restauration du fichier", OnSuccess::Nothing, move |repo| {
            repo.restore_file_from_save(&save, &path)
        });
    }

    /// Recrée une branche supprimée depuis la corbeille.
    pub fn restore_branch_from_trash(&mut self, entry: &TrashEntry) {
        let entry = entry.clone();
        let select = OnSuccess::Select(entry.branch.clone());
        self.run("Recréation de la branche", select, move |repo| {
            repo.restore_branch_from_trash(&entry)
        });
    }

    /// Garde une ombre de la corbeille au-delà de 7 jours.
    pub fn keep_shadow(&mut self, entry: &TrashEntry) {
        let entry = entry.clone();
        self.run("Mise de côté", OnSuccess::Nothing, move |repo| {
            repo.keep_shadow(&entry)?;
            Ok(format!(
                "L'ombre de {} est gardée : elle ne sera plus effacée.",
                entry.branch
            ))
        });
    }
}
