//! L'état de l'application graphique et ses actions.
//! Ce fichier ne dessine rien (c'est `views.rs`) et ne contient aucune logique Git
//! (c'est `rewind-core`) : il fait le lien entre les deux.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rewind_core::{
    create_sandbox, BranchNode, FileEntry, GitError, JournalEntry, MergeKind, MergePreview,
    PushPreview, RecentRepos, Repo, RepoStatus, RestorePreview, Version,
};

/// Délai entre deux relectures du dépôt.
const AUTO_REFRESH: Duration = Duration::from_secs(2);
/// Délai entre deux sauvegardes automatiques dans l'ombre.
const AUTOSAVE: Duration = Duration::from_secs(30);
/// Nombre maximum de versions affichées pour une branche.
const VERSIONS_LIMIT: usize = 50;

/// L'heure actuelle en secondes Unix.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// « à l'instant », « il y a 5 min », « il y a 2 h », « il y a 3 j ».
pub fn relative_time(timestamp: u64) -> String {
    let seconds = unix_now().saturating_sub(timestamp);
    match seconds {
        0..=59 => "à l'instant".to_string(),
        60..=3_599 => format!("il y a {} min", seconds / 60),
        3_600..=86_399 => format!("il y a {} h", seconds / 3_600),
        _ => format!("il y a {} j", seconds / 86_400),
    }
}

/// Les pages de l'application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Files,
    Tree,
    Timeline,
}

/// Une fenêtre de confirmation ouverte par-dessus la page.
pub enum Dialog {
    ConfirmUndo {
        description: String,
    },
    Rewind {
        entry: JournalEntry,
        preview: RestorePreview,
    },
    CreateBranch {
        from: String,
        name: String,
    },
    ConfirmDelete {
        branch: String,
    },
    Merge {
        preview: MergePreview,
    },
    Push {
        preview: PushPreview,
    },
}

/// Le message affiché en bas de la fenêtre après une action.
pub struct Notice {
    pub ok: bool,
    pub text: String,
}

/// Un dépôt ouvert, avec tout ce qu'on affiche.
pub struct Workspace {
    pub repo: Repo,
    pub status: Option<RepoStatus>,
    /// Journal des actions, de la plus récente à la plus ancienne.
    pub timeline: Vec<JournalEntry>,
    pub tree: Vec<BranchNode>,
    pub selected_branch: Option<String>,
    pub versions: Vec<Version>,
    pub last_save: Option<u64>,
    /// Vrai si une fusion avec conflits est en cours (à résoudre dans le terminal pour l'instant).
    pub merge_in_progress: bool,
    pub page: Page,
    pub commit_message: String,
    pub notice: Option<Notice>,
    pub dialog: Option<Dialog>,
    last_refresh: Instant,
    last_autosave: Option<Instant>,
}

impl Workspace {
    pub fn new(repo: Repo) -> Self {
        let mut workspace = Workspace {
            repo,
            status: None,
            timeline: Vec::new(),
            tree: Vec::new(),
            selected_branch: None,
            versions: Vec::new(),
            last_save: None,
            merge_in_progress: false,
            page: Page::Files,
            commit_message: String::new(),
            notice: None,
            dialog: None,
            last_refresh: Instant::now(),
            last_autosave: None,
        };
        workspace.refresh();
        workspace
    }

    /// Relit tout l'état du dépôt.
    pub fn refresh(&mut self) {
        match self.repo.status() {
            Ok(status) => self.status = Some(status),
            Err(error) => self.fail(error),
        }
        if let Ok(mut journal) = self.repo.journal() {
            journal.reverse();
            self.timeline = journal;
        }
        if let Ok(tree) = self.repo.branch_tree() {
            self.tree = tree;
        }
        self.merge_in_progress = matches!(self.repo.merge_state(), Ok(Some(_)));
        // La branche choisie dans l'arbre : par défaut, la branche actuelle.
        let still_there = self
            .selected_branch
            .as_ref()
            .is_some_and(|name| self.tree.iter().any(|n| &n.branch.name == name));
        if !still_there {
            self.selected_branch = self
                .tree
                .iter()
                .find(|n| n.branch.is_current)
                .map(|n| n.branch.name.clone());
        }
        self.load_versions();
        self.last_refresh = Instant::now();
    }

    /// Appelé à chaque image : relit le dépôt et sauvegarde dans l'ombre si besoin.
    pub fn tick(&mut self) {
        if self
            .last_autosave
            .is_none_or(|last| last.elapsed() >= AUTOSAVE)
        {
            let _ = self.repo.autosave();
            let _ = self.repo.sweep_shadows(unix_now());
            self.last_save = self
                .repo
                .current_branch()
                .and_then(|b| self.repo.shadow_saves(&b, 1).ok())
                .and_then(|saves| saves.first().map(|s| s.timestamp));
            self.last_autosave = Some(Instant::now());
        }
        if self.last_refresh.elapsed() >= AUTO_REFRESH {
            self.refresh();
        }
    }

    pub fn select_branch(&mut self, name: &str) {
        self.selected_branch = Some(name.to_string());
        self.load_versions();
    }

    fn load_versions(&mut self) {
        self.versions = match &self.selected_branch {
            Some(name) => self
                .repo
                .branch_versions(name, VERSIONS_LIMIT)
                .unwrap_or_default(),
            None => Vec::new(),
        };
    }

    pub fn selected_node(&self) -> Option<&BranchNode> {
        let name = self.selected_branch.as_ref()?;
        self.tree.iter().find(|n| &n.branch.name == name)
    }

    // --- Les actions : chacune appelle `core`, puis affiche le résultat. ---

    /// Indexe un fichier, ou le retire du commit s'il est déjà indexé.
    pub fn toggle_file(&mut self, file: &FileEntry, staged: bool) {
        let result = if staged {
            self.repo.unstage(file)
        } else {
            self.repo.stage(file)
        };
        self.report(result);
    }

    pub fn stage_all(&mut self) {
        let result = self.repo.stage_all();
        self.report(result);
    }

    pub fn commit(&mut self) {
        let result = self.repo.commit(&self.commit_message);
        if result.is_ok() {
            self.commit_message.clear();
        }
        self.report(result);
    }

    pub fn undo(&mut self) {
        let result = self.repo.undo_last();
        self.report(result);
    }

    pub fn ask_rewind(&mut self, entry: JournalEntry) {
        let preview = self
            .repo
            .load_snapshot(&entry.snapshot)
            .and_then(|snapshot| self.repo.preview_restore(&snapshot));
        match preview {
            Ok(preview) => self.dialog = Some(Dialog::Rewind { entry, preview }),
            Err(error) => self.fail(error),
        }
    }

    pub fn rewind(&mut self, entry: &JournalEntry) {
        let result = self.repo.rewind_to(entry);
        self.report(result);
    }

    pub fn switch_branch(&mut self, name: &str) {
        let result = self.repo.switch_branch(name);
        self.report(result);
    }

    pub fn create_branch(&mut self, name: &str, from: &str) {
        let result = self.repo.create_branch(name.trim(), from);
        if result.is_ok() {
            self.selected_branch = Some(name.trim().to_string());
        }
        self.report(result);
    }

    pub fn delete_branch(&mut self, name: &str) {
        let result = self.repo.delete_branch(name);
        self.report(result);
    }

    pub fn ask_merge(&mut self, source: &str) {
        match self.repo.merge_preview(source) {
            Ok(preview) if preview.kind == MergeKind::UpToDate => {
                self.notice = Some(Notice {
                    ok: true,
                    text: format!(
                        "Rien à fusionner : {} contient déjà tout le travail de {source}.",
                        preview.target
                    ),
                })
            }
            Ok(preview) => self.dialog = Some(Dialog::Merge { preview }),
            Err(error) => self.fail(error),
        }
    }

    pub fn merge(&mut self, source: &str) {
        let result = self.repo.merge_with_conflicts(source);
        self.report(result);
    }

    pub fn fetch(&mut self) {
        let result = self.repo.fetch();
        self.report(result);
    }

    pub fn pull(&mut self) {
        let result = self.repo.pull();
        self.report(result);
    }

    pub fn ask_push(&mut self) {
        match self.repo.push_preview() {
            Ok(preview) if preview.commits.is_empty() && !preview.sets_upstream => {
                self.notice = Some(Notice {
                    ok: true,
                    text: format!(
                        "Rien à envoyer : {} est à jour sur {}.",
                        preview.branch, preview.target
                    ),
                })
            }
            Ok(preview) => self.dialog = Some(Dialog::Push { preview }),
            Err(error) => self.fail(error),
        }
    }

    pub fn push(&mut self) {
        let result = self.repo.push();
        self.report(result);
    }

    /// Affiche le résultat d'une action et relit le dépôt.
    fn report(&mut self, result: Result<String, GitError>) {
        self.notice = Some(match result {
            Ok(text) => Notice { ok: true, text },
            Err(error) => Notice {
                ok: false,
                text: error.to_string(),
            },
        });
        self.refresh();
    }

    fn fail(&mut self, error: GitError) {
        self.notice = Some(Notice {
            ok: false,
            text: error.to_string(),
        });
    }
}

/// L'écran d'accueil : choisir un dépôt.
pub struct Chooser {
    pub recents: Vec<PathBuf>,
    pub path: String,
    pub error: Option<String>,
}

/// Ce qu'affiche la fenêtre : l'accueil, ou un dépôt ouvert.
pub enum Screen {
    Chooser(Chooser),
    // `Box` : un `Workspace` est gros ; on le range dans le tas pour que l'énumération
    // reste petite.
    Workspace(Box<Workspace>),
}

/// Ouvre un dépôt et le retient parmi les récents.
pub fn open(path: &Path) -> Result<Workspace, String> {
    let repo = Repo::discover(path).map_err(|e| e.to_string())?;
    if let Some(dir) = RecentRepos::default_dir() {
        let _ = RecentRepos::load(&dir).remember(repo.root());
    }
    Ok(Workspace::new(repo))
}

/// Crée un bac à sable et l'ouvre.
pub fn open_sandbox() -> Result<Workspace, String> {
    let dir = create_sandbox(&std::env::temp_dir()).map_err(|e| e.to_string())?;
    let mut workspace = open(&dir)?;
    workspace.notice = Some(Notice {
        ok: true,
        text: format!(
            "Bac à sable créé dans {} : lis LISEZ-MOI.md pour savoir quoi essayer.",
            dir.display()
        ),
    });
    Ok(workspace)
}

/// Les dépôts récents, pour l'écran d'accueil.
pub fn recents() -> Vec<PathBuf> {
    RecentRepos::default_dir()
        .map(|dir| RecentRepos::load(&dir).list())
        .unwrap_or_default()
}
