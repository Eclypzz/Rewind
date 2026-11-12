//! Les versions d'un fichier.

use super::*;

/// Nombre maximum de versions lues pour un fichier.
const FILE_VERSIONS_LIMIT: usize = 200;

/// Ce qu'affiche la page des versions d'un fichier.
#[derive(Debug, Clone, Default)]
pub struct FileView {
    /// Le chemin actuel du fichier.
    pub path: String,
    /// Ses versions, de la plus ancienne à la plus récente.
    pub versions: Vec<FileVersion>,
    /// La version choisie sur la barre de temps (indice dans `versions`).
    pub selected: usize,
    /// La version avec laquelle comparer ; `None` : la version juste avant.
    pub base: Option<usize>,
    /// Vrai : montrer le fichier entier ; faux : seulement ce qui a changé.
    pub show_content: bool,
    /// À l'ouverture, se placer sur la version de ce commit (sinon la plus récente).
    pub focus: Option<String>,
    pub diff: Vec<DiffLine>,
    pub content: String,
}

/// Lit ce qu'il faut pour afficher `view` : l'historique (si `with_history`),
/// puis les différences ou le contenu de la version choisie.
fn load_file_view(
    repo: &Repo,
    mut view: FileView,
    with_history: bool,
) -> Result<FileView, GitError> {
    if with_history {
        view.versions = repo.file_history(&view.path, FILE_VERSIONS_LIMIT)?;
        if view.versions.is_empty() {
            return Err(GitError::Refused(format!(
                "{} n'a pas encore d'historique : il n'a jamais été commité.",
                view.path
            )));
        }
        // On commence sur la version demandée, sinon sur la plus récente.
        let focus = view.focus.take();
        view.selected = view
            .versions
            .iter()
            .position(|v| Some(&v.commit) == focus.as_ref())
            .unwrap_or(view.versions.len() - 1);
        view.base = None;
    }
    let selected = &view.versions[view.selected];
    if view.show_content {
        view.content = repo.file_content(selected)?;
    } else {
        view.diff = match view.base.and_then(|b| view.versions.get(b)) {
            Some(base) if base != selected => repo.file_diff_between(base, selected)?,
            _ => repo.file_diff(selected)?,
        };
    }
    Ok(view)
}

impl Workspace {
    // --- Les versions d'un fichier. ---

    /// Ouvre la page des versions sur ce fichier.
    pub fn open_file_history(&mut self, path: &str) {
        self.open_file_history_at(path, None);
    }

    /// Ouvre la page des versions sur ce fichier, placée sur la version de `commit`.
    pub fn open_file_history_at(&mut self, path: &str, commit: Option<&str>) {
        self.page = Page::FileHistory;
        let view = FileView {
            path: path.to_string(),
            focus: commit.map(str::to_string),
            ..FileView::default()
        };
        self.load_file_view(view, true);
    }

    /// Change ce que montre la page des versions : version choisie, version de
    /// comparaison, contenu entier ou changements.
    pub fn show_file_version(&mut self, selected: usize, base: Option<usize>, show_content: bool) {
        let Some(mut view) = self.file_view.clone() else {
            return;
        };
        view.selected = selected.min(view.versions.len().saturating_sub(1));
        view.base = base;
        view.show_content = show_content;
        // On affiche tout de suite la nouvelle position ; le texte suit en arrière-plan.
        self.file_view = Some(view.clone());
        self.load_file_view(view, false);
    }

    pub(super) fn load_file_view(&mut self, view: FileView, with_history: bool) {
        let repo = self.repo.clone();
        // Une nouvelle lecture abandonne la précédente : si l'on fait glisser la
        // barre de temps, seule la dernière position compte.
        self.file_loading
            .start(move || load_file_view(&repo, view, with_history));
    }

    pub(super) fn poll_file_view(&mut self) {
        match self.file_loading.poll() {
            Some(Ok(view)) => self.file_view = Some(view),
            Some(Err(error)) => self.fail(error),
            None => {}
        }
    }

    /// Remet le fichier comme à cette version (annulable, comme toute action).
    pub fn restore_file_version(&mut self, path: &str, version: &FileVersion) {
        let path = path.to_string();
        let version = version.clone();
        self.run("Retour à cette version", OnSuccess::Nothing, move |repo| {
            repo.restore_file_version(&path, &version)
        });
    }
}
