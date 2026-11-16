//! L'état de l'application graphique et ses actions.
//! Ce module ne dessine rien (c'est `views`) et ne contient aucune logique Git
//! (c'est `rewind-core`) : il fait le lien entre les deux.
//!
//! Ici : l'état (`Workspace`), la relecture du dépôt en arrière-plan et le
//! lancement des actions (`run`). Chaque fonction a ensuite son fichier.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::background::Pending;
use rewind_core::{
    create_sandbox, default_backup_dir, BisectStep, BranchNode, DiffLine, FileEntry, FileVersion,
    GitError, GitHistoryEntry, JournalEntry, MergeKind, MergePreview, MergeState, PushPreview,
    RebasePreview, RecentRepos, Repo, RepoStatus, RestorePreview, RevertPreview, ShadowSave, Side,
    TrashEntry, Version, SANDBOX_TEST_COMMAND,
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
// Hash : une page peut servir de clé à une animation (voir iews/motion.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Files,
    Tree,
    Timeline,
    /// Visible seulement pendant une fusion avec des conflits.
    Conflicts,
    /// Les versions d'un fichier, avec une barre de temps.
    FileHistory,
    /// La recherche du commit qui a cassé quelque chose.
    Bisect,
    /// Assembler deux versions de fonctionnalités dans une branche d'essai.
    Assemble,
}

// Un fichier par fonction : chacun ajoute ses méthodes à `Workspace` avec son
// propre bloc `impl Workspace`. Rust accepte plusieurs blocs `impl` pour un même
// type, et un sous-module voit les champs privés de son module parent.
mod actions;
mod assembly;
mod bisect;
mod conflicts;
mod file_history;
#[cfg(test)]
pub(crate) mod tests;
mod timeline;

pub use assembly::AssemblyDraft;
pub use file_history::FileView;
use timeline::TabData;
pub use timeline::TimelineTab;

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
    AbortMerge,
    /// Ramener la branche sur un commit de l'historique Git.
    Reset {
        entry: GitHistoryEntry,
        preview: RestorePreview,
    },
    /// Remettre les fichiers comme dans une sauvegarde automatique.
    RestoreSave {
        save: ShadowSave,
        preview: RestorePreview,
    },
    Rebase {
        preview: RebasePreview,
    },
    /// Annuler retirerait des commits déjà envoyés : on propose de les défaire
    /// par un commit inverse (revert) à la place.
    Revert {
        commits: Vec<String>,
        preview: RevertPreview,
    },
    RestoreFile {
        path: String,
        version: FileVersion,
    },
}

/// Nombre de versions proposées comme « la dernière qui marchait ».
const GOOD_VERSIONS_LIMIT: usize = 30;

/// Le message affiché en bas de la fenêtre après une action.
pub struct Notice {
    pub ok: bool,
    pub text: String,
}

/// Le résultat d'une relecture complète du dépôt.
///
/// Relire le dépôt lance une vingtaine de commandes `git`, soit plus d'une seconde
/// sous Windows. Faite dans le fil de la fenêtre, cette relecture la gèle : on la
/// fait donc dans un autre fil d'exécution, qui renvoie ce résultat une fois prêt.
struct Reading {
    /// Le numéro de la demande : une relecture dépassée par une plus récente est jetée.
    generation: u64,
    status: Result<RepoStatus, GitError>,
    timeline: Option<Vec<JournalEntry>>,
    tree: Option<Vec<BranchNode>>,
    tracked: Option<Vec<String>>,
    merge: Option<MergeState>,
    bisect: Option<BisectStep>,
    selected_branch: Option<String>,
    versions: Vec<Version>,
    /// `Some` seulement si une sauvegarde dans l'ombre vient d'être faite.
    last_save: Option<Option<u64>>,
}

/// Relit tout le dépôt (et, si `autosave`, sauvegarde dans l'ombre et copie hors
/// du dépôt dans `backup`).
/// Fonction libre, sans `&self` : elle peut tourner dans n'importe quel fil.
fn read_repo(
    repo: &Repo,
    generation: u64,
    selected: Option<String>,
    autosave: bool,
    backup: Option<&Path>,
) -> Reading {
    let last_save = autosave.then(|| {
        // Sauvegarde, corbeille et copie hors du dépôt : voir `Repo::protect`.
        let _ = repo.protect(unix_now(), backup);
        repo.current_branch()
            .and_then(|b| repo.shadow_saves(&b, 1).ok())
            .and_then(|saves| saves.first().map(|s| s.timestamp))
    });
    let tree = repo.branch_tree().ok();
    // La branche choisie dans l'arbre : par défaut, la branche actuelle.
    let nodes = tree.as_deref().unwrap_or_default();
    let selected = selected
        .filter(|name| nodes.iter().any(|n| &n.branch.name == name))
        .or_else(|| {
            nodes
                .iter()
                .find(|n| n.branch.is_current)
                .map(|n| n.branch.name.clone())
        });
    let versions = selected
        .as_ref()
        .and_then(|name| repo.branch_versions(name, VERSIONS_LIMIT).ok())
        .unwrap_or_default();
    Reading {
        generation,
        status: repo.status(),
        timeline: repo.journal().ok().map(|mut journal| {
            journal.reverse();
            journal
        }),
        tree,
        tracked: repo.tracked_files().ok(),
        merge: repo.merge_state().ok().flatten(),
        bisect: repo.bisect_current().ok().flatten(),
        selected_branch: selected,
        versions,
        last_save,
    }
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
    /// La fusion en cours, avec ses conflits à résoudre.
    pub merge: Option<MergeState>,
    pub page: Page,
    pub commit_message: String,
    pub notice: Option<Notice>,
    pub dialog: Option<Dialog>,
    last_refresh: Instant,
    last_autosave: Option<Instant>,
    /// Numéro de la dernière relecture demandée.
    generation: u64,
    /// La relecture du dépôt en cours.
    loading: Pending<Reading>,
    /// L'action qui tourne en arrière-plan, s'il y en a une.
    action: Pending<Result<Done, GitError>>,
    /// Ce qu'il restera à faire quand cette action aura réussi.
    on_success: OnSuccess,
    /// Les fichiers suivis par Git, pour la page des versions.
    pub tracked: Vec<String>,
    /// Le filtre tapé au-dessus de la liste des fichiers.
    pub file_filter: String,
    /// Le fichier dont on regarde les versions.
    pub file_view: Option<FileView>,
    /// La lecture en cours pour la page des versions.
    file_loading: Pending<Result<FileView, GitError>>,
    /// La recherche du commit fautif : la version à tester, ou le coupable trouvé.
    pub bisect: Option<BisectStep>,
    /// Les versions précédentes, pour choisir « la dernière qui marchait ».
    pub good_versions: Vec<Version>,
    good_loading: Pending<Result<Vec<Version>, GitError>>,
    /// La commande qui teste le projet, pour le mode automatique.
    pub bisect_command: String,
    /// L'assemblage en préparation.
    pub assembly: AssemblyDraft,
    assembly_versions: [Pending<Result<Vec<Version>, GitError>>; 2],
    assembly_preview: Pending<Result<MergePreview, GitError>>,
    /// L'onglet choisi dans la page Chronologie, et le contenu des autres onglets.
    pub timeline_tab: TimelineTab,
    pub git_history: Vec<GitHistoryEntry>,
    pub saves: Vec<ShadowSave>,
    pub trash: Vec<TrashEntry>,
    /// Les sauvegardes retrouvées hors du dépôt, absentes d'ici (dépôt recloné).
    pub missing_backups: usize,
    tab_loading: Pending<Result<Option<TabData>, GitError>>,
    /// Où copier les sauvegardes hors du dépôt (`None` : pas de copie).
    pub backup: Option<PathBuf>,
}

/// Ce que rapporte une action réussie : son message, et pour la recherche du
/// commit fautif, la nouvelle étape.
pub struct Done {
    text: String,
    bisect: Option<BisectStep>,
}

/// La plupart des actions de `core` rapportent un simple message : `From` permet
/// de le convertir en `Done` avec `.into()`.
impl From<String> for Done {
    fn from(text: String) -> Self {
        Done { text, bisect: None }
    }
}

/// Ce qu'il reste à faire dans la fenêtre quand une action réussit.
enum OnSuccess {
    Nothing,
    /// Après un commit : vider la zone du message.
    ClearMessage,
    /// Après une création de branche : la choisir dans l'arbre.
    Select(String),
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
            merge: None,
            page: Page::Files,
            commit_message: String::new(),
            notice: None,
            dialog: None,
            last_refresh: Instant::now(),
            last_autosave: None,
            generation: 0,
            loading: Pending::default(),
            action: Pending::default(),
            on_success: OnSuccess::Nothing,
            tracked: Vec::new(),
            file_filter: String::new(),
            file_view: None,
            file_loading: Pending::default(),
            bisect: None,
            good_versions: Vec::new(),
            good_loading: Pending::default(),
            bisect_command: String::new(),
            assembly: AssemblyDraft::default(),
            assembly_versions: Default::default(),
            assembly_preview: Pending::default(),
            timeline_tab: TimelineTab::Actions,
            git_history: Vec::new(),
            saves: Vec::new(),
            trash: Vec::new(),
            missing_backups: 0,
            tab_loading: Pending::default(),
            // Les tests n'écrivent jamais dans le dossier de l'utilisateur : pas de copie.
            backup: if cfg!(test) {
                None
            } else {
                default_backup_dir()
            },
        };
        // À l'ouverture, on attend la première lecture : la fenêtre s'affiche remplie.
        workspace.refresh();
        // Dans le bac à sable, la commande de test est connue : on la propose.
        workspace.bisect_command = if workspace.repo.name().starts_with("rewind-bac-a-sable") {
            SANDBOX_TEST_COMMAND.to_string()
        } else {
            "cargo test".to_string()
        };
        workspace
    }

    /// Relit tout l'état du dépôt, en attendant le résultat (bloque la fenêtre).
    pub fn refresh(&mut self) {
        self.generation += 1;
        let reading = read_repo(
            &self.repo,
            self.generation,
            self.selected_branch.clone(),
            false,
            None,
        );
        self.apply(reading);
    }

    /// Lance une relecture en arrière-plan ; `tick` en récupérera le résultat.
    pub fn refresh_in_background(&mut self) {
        let autosave = self
            .last_autosave
            .is_none_or(|last| last.elapsed() >= AUTOSAVE);
        if autosave {
            self.last_autosave = Some(Instant::now());
        }
        self.generation += 1;
        // Le fil reçoit ses propres copies (`move`) : il ne peut pas emprunter
        // `self`, qui pourrait disparaître avant lui.
        let repo = self.repo.clone();
        let generation = self.generation;
        let selected = self.selected_branch.clone();
        let backup = self.backup.clone();
        self.loading
            .start(move || read_repo(&repo, generation, selected, autosave, backup.as_deref()));
    }

    /// Vrai pendant qu'une relecture tourne en arrière-plan.
    pub fn is_loading(&self) -> bool {
        self.loading.is_running()
            || self.file_loading.is_running()
            || self.good_loading.is_running()
            || self.assembly_versions.iter().any(Pending::is_running)
            || self.assembly_preview.is_running()
            || self.tab_loading.is_running()
    }

    /// Range dans l'état le résultat d'une relecture, sauf s'il est dépassé.
    fn apply(&mut self, reading: Reading) {
        if reading.generation != self.generation {
            return;
        }
        match reading.status {
            Ok(status) => self.status = Some(status),
            Err(error) => self.fail(error),
        }
        if let Some(timeline) = reading.timeline {
            self.timeline = timeline;
        }
        if let Some(tree) = reading.tree {
            self.tree = tree;
        }
        if let Some(tracked) = reading.tracked {
            self.tracked = tracked;
        }
        // Une fusion vient de s'arrêter sur des conflits : on montre la page qui
        // les résout. Elle est finie (ou abandonnée) : on quitte cette page.
        match (&self.merge, &reading.merge) {
            (None, Some(_)) => self.page = Page::Conflicts,
            (Some(_), None) if self.page == Page::Conflicts => self.page = Page::Files,
            _ => {}
        }
        self.merge = reading.merge;
        // Une recherche en cours (lancée avant, peut-être dans le terminal) : on
        // montre sa page. Le coupable trouvé, lui, reste affiché jusqu'à « Fermer ».
        match (&self.bisect, reading.bisect) {
            (None, Some(step)) => {
                self.page = Page::Bisect;
                self.bisect = Some(step);
            }
            (Some(BisectStep::Testing { .. }), step) => self.bisect = step,
            _ => {}
        }
        self.selected_branch = reading.selected_branch;
        self.versions = reading.versions;
        if let Some(last_save) = reading.last_save {
            self.last_save = last_save;
        }
        self.last_refresh = Instant::now();
        // Les onglets de la chronologie suivent le dépôt, mais seulement s'ils sont
        // visibles : ils demandent des commandes `git` en plus.
        self.load_timeline_tab();
    }

    /// Appelé à chaque image : récupère la relecture finie, ou en lance une
    /// (avec sauvegarde dans l'ombre) quand il est temps. Ne bloque jamais.
    pub fn tick(&mut self) {
        self.poll_action();
        self.poll_file_view();
        self.poll_assembly();
        match self.tab_loading.poll() {
            Some(Ok(Some(TabData::Git(entries)))) => self.git_history = entries,
            Some(Ok(Some(TabData::Saves(saves)))) => self.saves = saves,
            Some(Ok(Some(TabData::Trash(trash, missing)))) => {
                self.trash = trash;
                self.missing_backups = missing;
            }
            Some(Err(error)) => self.fail(error),
            Some(Ok(None)) | None => {}
        }
        match self.good_loading.poll() {
            Some(Ok(versions)) => self.good_versions = versions,
            Some(Err(error)) => self.fail(error),
            None => {}
        }
        if let Some(reading) = self.loading.poll() {
            self.apply(reading);
        }
        let autosave_due = self
            .last_autosave
            .is_none_or(|last| last.elapsed() >= AUTOSAVE);
        // Pas de relecture pendant une action : elle en lancera une en finissant.
        if !self.loading.is_running()
            && !self.action.is_running()
            && (autosave_due || self.last_refresh.elapsed() >= AUTO_REFRESH)
        {
            self.refresh_in_background();
        }
    }

    /// Choisit une branche dans l'arbre ; ses versions arrivent en arrière-plan.
    pub fn select_branch(&mut self, name: &str) {
        if self.selected_branch.as_deref() == Some(name) {
            return;
        }
        self.selected_branch = Some(name.to_string());
        // On vide la liste plutôt que d'afficher les versions de l'ancienne branche.
        self.versions.clear();
        self.refresh_in_background();
    }

    pub fn selected_node(&self) -> Option<&BranchNode> {
        let name = self.selected_branch.as_ref()?;
        self.tree.iter().find(|n| &n.branch.name == name)
    }

    // --- Les actions : chacune appelle `core` dans un fil à part (voir `run`). ---

    /// Lance une action en arrière-plan ; `tick` affichera son résultat.
    ///
    /// Pourquoi : avant d'agir, `core` prend une photo du dépôt pour pouvoir tout
    /// annuler (la règle d'or), soit environ une seconde de commandes `git` sous
    /// Windows. Dans le fil de la fenêtre, chaque clic la gèlerait pendant ce temps.
    ///
    /// `F: FnOnce(&Repo) -> … + Send + 'static` : `action` est une *closure* appelée
    /// une seule fois, qu'on peut envoyer dans un autre fil (`Send`) et qui ne garde
    /// aucun emprunt vers la fenêtre (`'static`) : elle possède tout ce qu'elle utilise.
    ///
    /// `T: Into<Done>` : l'action peut rapporter un simple message (`String`) ou
    /// directement un `Done`.
    fn run<F, T>(&mut self, label: &str, on_success: OnSuccess, action: F)
    where
        F: FnOnce(&Repo) -> Result<T, GitError> + Send + 'static,
        T: Into<Done>,
    {
        // Une seule action à la fois : deux photos de sécurité simultanées
        // pourraient s'emmêler dans le journal.
        if self.action.is_running() {
            self.notice = Some(Notice {
                ok: false,
                text: "Une action est déjà en cours : attends qu'elle se termine.".to_string(),
            });
            return;
        }
        let repo = self.repo.clone();
        // `map(Into::into)` convertit le résultat en `Done`, quel que soit `T`.
        self.action.start(move || action(&repo).map(Into::into));
        self.on_success = on_success;
        self.notice = Some(Notice {
            ok: true,
            text: format!("{label}…"),
        });
    }

    /// Pour les tests : appelle `tick` comme le ferait la fenêtre, jusqu'à ce que
    /// l'action et la relecture en cours soient finies.
    #[cfg(test)]
    pub fn wait_until_idle(&mut self) {
        let start = Instant::now();
        while self.is_loading() || self.is_acting() {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "attente trop longue"
            );
            std::thread::sleep(Duration::from_millis(20));
            self.tick();
        }
    }

    /// Vrai tant qu'une action tourne en arrière-plan.
    pub fn is_acting(&self) -> bool {
        self.action.is_running()
    }

    /// Change de page ; certaines lisent alors ce qu'il leur faut, en arrière-plan.
    pub fn go_to(&mut self, page: Page) {
        self.page = page;
        self.load_timeline_tab();
        if page == Page::Bisect && self.bisect.is_none() {
            let repo = self.repo.clone();
            self.good_loading
                .start(move || repo.previous_versions(GOOD_VERSIONS_LIMIT));
        }
    }

    /// Récupère le résultat de l'action en cours, s'il est arrivé.
    fn poll_action(&mut self) {
        let was_running = self.action.is_running();
        let result = match self.action.poll() {
            Some(result) => result,
            // Plus rien en cours, mais pas de réponse : le fil a planté.
            None if was_running && !self.action.is_running() => Err(GitError::Io(
                "l'action s'est interrompue avant la fin".to_string(),
            )),
            None => return,
        };
        // `mem::replace` reprend la consigne et laisse `Nothing` à sa place.
        let on_success = std::mem::replace(&mut self.on_success, OnSuccess::Nothing);
        if let Ok(done) = &result {
            match on_success {
                OnSuccess::Nothing => {}
                OnSuccess::ClearMessage => self.commit_message.clear(),
                OnSuccess::Select(name) => self.selected_branch = Some(name),
            }
            if let Some(step) = &done.bisect {
                self.bisect = Some(step.clone());
            }
        }
        // Annuler retirerait des commits déjà envoyés : au lieu d'un simple message
        // d'erreur, on propose directement la bonne solution (un commit inverse).
        if let Err(GitError::AlreadyPushed(commits)) = &result {
            if let Ok(preview) = self.repo.preview_revert(commits) {
                self.dialog = Some(Dialog::Revert {
                    commits: commits.clone(),
                    preview,
                });
                self.notice = None;
                return;
            }
        }
        self.report(result.map(|done| done.text));
    }

    /// Affiche le résultat d'une action et relit le dépôt.
    ///
    /// Les fichiers et la chronologie sont relus tout de suite (deux commandes
    /// rapides) pour que l'action se voie aussitôt ; le reste arrive en arrière-plan.
    fn report(&mut self, result: Result<String, GitError>) {
        self.notice = Some(match result {
            Ok(text) => Notice { ok: true, text },
            Err(error) => Notice {
                ok: false,
                text: error.to_string(),
            },
        });
        if let Ok(status) = self.repo.status() {
            self.status = Some(status);
        }
        if let Ok(mut journal) = self.repo.journal() {
            journal.reverse();
            self.timeline = journal;
        }
        self.refresh_in_background();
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
