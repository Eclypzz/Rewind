//! L'état de l'application graphique et ses actions.
//! Ce fichier ne dessine rien (c'est `views.rs`) et ne contient aucune logique Git
//! (c'est `rewind-core`) : il fait le lien entre les deux.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::background::Pending;
use rewind_core::{
    create_sandbox, BisectStep, BranchNode, DiffLine, FileEntry, FileVersion, GitError,
    GitHistoryEntry, JournalEntry, MergeKind, MergePreview, MergeState, PushPreview, RebasePreview,
    RecentRepos, Repo, RepoStatus, RestorePreview, ShadowSave, Side, TrashEntry, Version,
    SANDBOX_TEST_COMMAND,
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
    /// Visible seulement pendant une fusion avec des conflits.
    Conflicts,
    /// Les versions d'un fichier, avec une barre de temps.
    FileHistory,
    /// La recherche du commit qui a cassé quelque chose.
    Bisect,
    /// Assembler deux versions de fonctionnalités dans une branche d'essai.
    Assemble,
}

/// Les onglets de la page Chronologie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
enum TabData {
    Git(Vec<GitHistoryEntry>),
    Saves(Vec<ShadowSave>),
    Trash(Vec<TrashEntry>),
}

/// Lit le contenu d'un onglet ; `None` pour l'onglet des actions.
fn load_tab(repo: &Repo, tab: TimelineTab) -> Result<Option<TabData>, GitError> {
    Ok(Some(match tab {
        TimelineTab::Actions => return Ok(None),
        TimelineTab::Git => TabData::Git(repo.git_history(GIT_HISTORY_LIMIT)?),
        TimelineTab::Saves => TabData::Saves(match repo.current_branch() {
            Some(branch) => repo.shadow_saves(&branch, SAVES_LIMIT)?,
            None => Vec::new(),
        }),
        TimelineTab::Trash => TabData::Trash(repo.trash()?),
    }))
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
    RestoreFile {
        path: String,
        version: FileVersion,
    },
}

/// L'assemblage en préparation : une branche et une version de chaque côté.
/// Les tableaux `[_; 2]` rangent les deux côtés : 0 = la première, 1 = la seconde.
#[derive(Default)]
pub struct AssemblyDraft {
    pub branches: [Option<String>; 2],
    /// Les versions de chaque branche, de la plus ancienne à la plus récente.
    pub versions: [Vec<Version>; 2],
    /// La version choisie de chaque côté (indice dans `versions`).
    pub chosen: [Option<usize>; 2],
    /// Le nom de la branche d'essai (proposé, modifiable).
    pub name: String,
    /// Ce que donnerait l'assemblage, calculé sans rien toucher.
    pub preview: Option<MergePreview>,
}

impl AssemblyDraft {
    /// (commit, libellé) de la version choisie d'un côté : « connexion v2 ».
    pub fn choice(&self, side: usize) -> Option<(String, String)> {
        let branch = self.branches[side].as_ref()?;
        let version = self.versions[side].get(self.chosen[side]?)?;
        Some((
            version.commit.clone(),
            format!("{branch} v{}", version.number),
        ))
    }
}

/// Nombre de versions proposées comme « la dernière qui marchait ».
const GOOD_VERSIONS_LIMIT: usize = 30;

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

/// Le message d'une étape de la recherche du commit fautif, avec l'étape elle-même.
fn bisect_done(step: BisectStep) -> Done {
    let text = match &step {
        BisectStep::Testing {
            commit, remaining, ..
        } => format!(
            "Ton dossier montre la version {} « {} » : teste-la ({remaining} suspects).",
            commit.short, commit.subject
        ),
        BisectStep::Found(culprit) => format!(
            "Coupable trouvé : {} « {} ». Tu es revenu à ton point de départ.",
            culprit.short, culprit.subject
        ),
    };
    Done {
        text,
        bisect: Some(step),
    }
}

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

/// Relit tout le dépôt (et sauvegarde dans l'ombre si `autosave`).
/// Fonction libre, sans `&self` : elle peut tourner dans n'importe quel fil.
fn read_repo(repo: &Repo, generation: u64, selected: Option<String>, autosave: bool) -> Reading {
    let last_save = autosave.then(|| {
        let _ = repo.autosave();
        let _ = repo.sweep_shadows(unix_now());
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
    tab_loading: Pending<Result<Option<TabData>, GitError>>,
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
            tab_loading: Pending::default(),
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
        self.loading
            .start(move || read_repo(&repo, generation, selected, autosave));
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
            Some(Ok(Some(TabData::Trash(trash)))) => self.trash = trash,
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

    /// Indexe un fichier, ou le retire du commit s'il est déjà indexé.
    pub fn toggle_file(&mut self, file: &FileEntry, staged: bool) {
        // `clone` : la closure doit posséder le fichier, pas l'emprunter.
        let file = file.clone();
        if staged {
            self.run("Retrait du commit", OnSuccess::Nothing, move |repo| {
                repo.unstage(&file)
            });
        } else {
            self.run("Ajout au commit", OnSuccess::Nothing, move |repo| {
                repo.stage(&file)
            });
        }
    }

    pub fn stage_all(&mut self) {
        self.run("Ajout de tous les fichiers", OnSuccess::Nothing, |repo| {
            repo.stage_all()
        });
    }

    pub fn commit(&mut self) {
        let message = self.commit_message.clone();
        // Le message n'est effacé qu'en cas de réussite : un échec ne le perd pas.
        self.run("Commit", OnSuccess::ClearMessage, move |repo| {
            repo.commit(&message)
        });
    }

    pub fn undo(&mut self) {
        self.run("Annulation", OnSuccess::Nothing, |repo| repo.undo_last());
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
        let entry = entry.clone();
        self.run("Retour en arrière", OnSuccess::Nothing, move |repo| {
            repo.rewind_to(&entry)
        });
    }

    pub fn switch_branch(&mut self, name: &str) {
        let name = name.to_string();
        self.run("Changement de branche", OnSuccess::Nothing, move |repo| {
            repo.switch_branch(&name)
        });
    }

    pub fn create_branch(&mut self, name: &str, from: &str) {
        let name = name.trim().to_string();
        let from = from.to_string();
        let select = OnSuccess::Select(name.clone());
        self.run("Création de la branche", select, move |repo| {
            repo.create_branch(&name, &from)
        });
    }

    pub fn delete_branch(&mut self, name: &str) {
        let name = name.to_string();
        self.run(
            "Suppression de la branche",
            OnSuccess::Nothing,
            move |repo| repo.delete_branch(&name),
        );
    }

    pub fn restore_archived(&mut self, name: &str) {
        let name = name.to_string();
        self.run(
            "Recréation de la branche",
            OnSuccess::Nothing,
            move |repo| repo.restore_archived(&name),
        );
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
        let source = source.to_string();
        self.run("Fusion", OnSuccess::Nothing, move |repo| {
            repo.merge_with_conflicts(&source)
        });
    }

    pub fn fetch(&mut self) {
        self.run("Lecture du dépôt distant", OnSuccess::Nothing, |repo| {
            repo.fetch()
        });
    }

    pub fn pull(&mut self) {
        self.run("Récupération (pull)", OnSuccess::Nothing, |repo| {
            repo.pull()
        });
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
        self.run("Envoi (push)", OnSuccess::Nothing, |repo| repo.push());
    }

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

    // --- La recherche du commit fautif. ---

    /// Lance la recherche : `good` est la dernière version qui marchait.
    pub fn bisect_start(&mut self, good: &str) {
        let good = good.to_string();
        self.run("Début de la recherche", OnSuccess::Nothing, move |repo| {
            repo.bisect_start(&good).map(bisect_done)
        });
    }

    /// Répond à « est-ce que ça marche ? » pour la version affichée.
    pub fn bisect_mark(&mut self, works: bool) {
        self.run("Version suivante", OnSuccess::Nothing, move |repo| {
            repo.bisect_mark(works).map(bisect_done)
        });
    }

    /// Mode automatique : rewind lance la commande sur chaque version à tester.
    pub fn bisect_run(&mut self) {
        let command = self.bisect_command.trim().to_string();
        let label = format!("Recherche automatique (« {command} » sur chaque version)");
        self.run(&label, OnSuccess::Nothing, move |repo| {
            repo.bisect_run(&command).map(bisect_done)
        });
    }

    /// Abandonne la recherche : retour au point de départ.
    pub fn bisect_abort(&mut self) {
        self.run("Abandon de la recherche", OnSuccess::Nothing, |repo| {
            repo.bisect_abort()?;
            Ok("Recherche abandonnée : tu es revenu à ton point de départ.".to_string())
        });
    }

    /// Ferme le résultat d'une recherche terminée.
    pub fn close_bisect(&mut self) {
        self.bisect = None;
        self.go_to(Page::Bisect);
    }

    // --- La chronologie : historique Git, sauvegardes auto, corbeille. ---

    /// Change d'onglet dans la chronologie ; son contenu arrive en arrière-plan.
    pub fn set_timeline_tab(&mut self, tab: TimelineTab) {
        self.timeline_tab = tab;
        // Lecture immédiate : elle remplace celle de l'onglet précédent, s'il y en avait une.
        self.start_tab_loading();
    }

    /// Relit l'onglet visible de la chronologie, sauf s'il est déjà en lecture.
    fn load_timeline_tab(&mut self) {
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
        if tab != TimelineTab::Actions {
            self.tab_loading.start(move || load_tab(&repo, tab));
        }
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

    // --- Le rebase. ---

    /// Montre ce que ferait le rebase de la branche actuelle sur `onto`.
    pub fn ask_rebase(&mut self, onto: &str) {
        match self.repo.rebase_preview(onto) {
            Ok(preview) if preview.up_to_date => {
                self.notice = Some(Notice {
                    ok: true,
                    text: format!(
                        "Rien à rebaser : {} part déjà du dernier commit de {onto}.",
                        preview.branch
                    ),
                })
            }
            Ok(preview) => self.dialog = Some(Dialog::Rebase { preview }),
            Err(error) => self.fail(error),
        }
    }

    pub fn rebase(&mut self, onto: &str) {
        let onto = onto.to_string();
        self.run("Rebase", OnSuccess::Nothing, move |repo| repo.rebase(&onto));
    }

    // --- L'assemblage de deux versions. ---

    /// Ouvre la page d'assemblage, avec `first` comme première branche.
    pub fn start_assembly(&mut self, first: &str) {
        self.assembly = AssemblyDraft::default();
        self.go_to(Page::Assemble);
        self.assembly_choose_branch(0, first);
    }

    /// Choisit la branche d'un côté ; ses versions arrivent en arrière-plan.
    pub fn assembly_choose_branch(&mut self, side: usize, branch: &str) {
        self.assembly.branches[side] = Some(branch.to_string());
        self.assembly.versions[side].clear();
        self.assembly.chosen[side] = None;
        self.assembly.preview = None;
        let repo = self.repo.clone();
        let branch = branch.to_string();
        self.assembly_versions[side].start(move || repo.branch_versions(&branch, VERSIONS_LIMIT));
    }

    /// Choisit la version d'un côté. Dès que les deux sont choisies, rewind
    /// propose un nom et calcule l'aperçu.
    pub fn assembly_choose_version(&mut self, side: usize, index: usize) {
        self.assembly.chosen[side] = Some(index);
        self.assembly.preview = None;
        let (Some((first, first_label)), Some((second, second_label))) =
            (self.assembly.choice(0), self.assembly.choice(1))
        else {
            return;
        };
        // Nom proposé : « essai-connexion-v1-couleurs-v2 ».
        self.assembly.name = format!("essai-{first_label}-{second_label}").replace(' ', "-");
        let repo = self.repo.clone();
        self.assembly_preview
            .start(move || repo.assembly_preview(&first, &first_label, &second, &second_label));
    }

    /// Crée la branche d'essai et y assemble les deux versions (annulable).
    pub fn assemble(&mut self) {
        let (Some(first_branch), Some((first, first_label)), Some((second, second_label))) = (
            self.assembly.branches[0].clone(),
            self.assembly.choice(0),
            self.assembly.choice(1),
        ) else {
            return;
        };
        let name = self.assembly.name.trim().to_string();
        let select = OnSuccess::Select(name.clone());
        self.run("Assemblage", select, move |repo| {
            repo.assemble(
                &name,
                &first_branch,
                &first,
                &first_label,
                &second,
                &second_label,
            )
        });
    }

    fn poll_assembly(&mut self) {
        for side in 0..2 {
            match self.assembly_versions[side].poll() {
                Some(Ok(versions)) => self.assembly.versions[side] = versions,
                Some(Err(error)) => self.fail(error),
                None => {}
            }
        }
        match self.assembly_preview.poll() {
            Some(Ok(preview)) => self.assembly.preview = Some(preview),
            Some(Err(error)) => self.fail(error),
            None => {}
        }
    }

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

    fn load_file_view(&mut self, view: FileView, with_history: bool) {
        let repo = self.repo.clone();
        // Une nouvelle lecture abandonne la précédente : si l'on fait glisser la
        // barre de temps, seule la dernière position compte.
        self.file_loading
            .start(move || load_file_view(&repo, view, with_history));
    }

    fn poll_file_view(&mut self) {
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Un espace de travail sur un bac à sable neuf.
    fn sandbox_workspace(name: &str) -> Workspace {
        let parent = std::env::temp_dir().join(format!("rewind-gui-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&parent).unwrap();
        let dir = create_sandbox(&parent).unwrap();
        Workspace::new(Repo::discover(&dir).unwrap())
    }

    #[test]
    fn la_relecture_du_depot_ne_gele_pas_la_fenetre() {
        let mut ws = sandbox_workspace("relecture");
        // Premier `tick` : sauvegarde dans l'ombre et relecture sont dues.
        let start = Instant::now();
        ws.tick();
        let elapsed = start.elapsed();
        assert!(ws.is_loading(), "la relecture doit tourner en arrière-plan");
        assert!(
            elapsed < Duration::from_millis(200),
            "tick a bloqué la fenêtre {elapsed:?}"
        );
        ws.wait_until_idle();
        assert!(
            ws.last_save.is_some(),
            "la sauvegarde dans l'ombre a eu lieu"
        );
    }

    #[test]
    fn choisir_une_branche_charge_ses_versions_en_arriere_plan() {
        let mut ws = sandbox_workspace("versions");
        ws.select_branch("connexion");
        // L'utilisateur change d'avis avant la fin : seule la dernière demande compte.
        ws.select_branch("couleurs");
        assert!(
            ws.versions.is_empty(),
            "pas les versions d'une autre branche"
        );
        ws.wait_until_idle();
        assert_eq!(ws.selected_branch.as_deref(), Some("couleurs"));
        let expected = ws.repo.branch_versions("couleurs", VERSIONS_LIMIT).unwrap();
        assert_eq!(ws.versions.len(), expected.len());
        assert!(!ws.versions.is_empty());
    }

    #[test]
    fn un_clic_sur_une_action_ne_gele_pas_la_fenetre() {
        let mut ws = sandbox_workspace("clic");
        let file = ws.status.as_ref().unwrap().files[0].clone();
        let start = Instant::now();
        ws.toggle_file(&file, false);
        let elapsed = start.elapsed();
        assert!(ws.is_acting(), "l'action doit tourner en arrière-plan");
        assert!(
            elapsed < Duration::from_millis(200),
            "le clic a bloqué {elapsed:?}"
        );

        // Une deuxième action pendant la première est refusée, avec un message.
        ws.stage_all();
        assert!(ws.notice.as_ref().is_some_and(|n| !n.ok));

        ws.wait_until_idle();
        let files = &ws.status.as_ref().unwrap().files;
        let staged = files
            .iter()
            .any(|f| f.path == file.path && f.index.is_some());
        assert!(staged, "le fichier a été ajouté au commit");
        assert_eq!(
            ws.timeline.len(),
            1,
            "l'action est au journal, donc annulable"
        );
    }

    #[test]
    fn le_message_de_commit_n_est_efface_qu_en_cas_de_reussite() {
        let mut ws = sandbox_workspace("commit");
        // Rien d'indexé : le commit échoue, le message doit rester.
        ws.commit_message = "Mon travail".to_string();
        ws.commit();
        ws.wait_until_idle();
        assert_eq!(ws.commit_message, "Mon travail");

        ws.stage_all();
        ws.wait_until_idle();
        ws.commit();
        ws.wait_until_idle();
        assert!(ws.notice.as_ref().is_some_and(|n| n.ok));
        assert!(ws.commit_message.is_empty());
    }

    /// Un dépôt où `main` et `f1` ont modifié la même ligne : les fusionner crée un conflit.
    pub(crate) fn conflict_workspace(name: &str) -> Workspace {
        let dir = std::env::temp_dir().join(format!("rewind-gui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(["-c", "user.name=Test", "-c", "user.email=test@exemple.fr"])
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        let write = |text: &str| std::fs::write(dir.join("menu.txt"), text).unwrap();
        git(&["init", "-q", "-b", "main"]);
        write("Menu du jour\n");
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "Menu"]);
        git(&["branch", "f1"]);
        write("Menu du jour : pizza\n");
        git(&["commit", "-q", "-am", "Pizza"]);
        git(&["switch", "-q", "f1"]);
        write("Menu du jour : salade\n");
        git(&["commit", "-q", "-am", "Salade"]);
        git(&["switch", "-q", "main"]);
        Workspace::new(Repo::discover(&dir).unwrap())
    }

    #[test]
    fn une_fusion_en_conflit_se_resout_dans_l_application() {
        let mut ws = conflict_workspace("conflit");
        ws.merge("f1");
        ws.wait_until_idle();
        // La fusion s'est arrêtée sur le conflit : la page qui le résout s'ouvre seule.
        assert_eq!(ws.page, Page::Conflicts);
        let merge = ws.merge.clone().expect("fusion en cours");
        assert_eq!(merge.conflicts.len(), 1);
        assert_eq!(
            merge.conflicts[0].hunks[0].theirs,
            ["Menu du jour : salade"]
        );

        ws.resolve_conflict("menu.txt", Side::Theirs);
        ws.wait_until_idle();
        assert!(ws.merge.as_ref().unwrap().conflicts.is_empty());

        ws.merge_continue();
        ws.wait_until_idle();
        assert!(ws.merge.is_none(), "fusion terminée");
        assert_eq!(ws.page, Page::Files, "on quitte la page des conflits");
        let content = std::fs::read_to_string(ws.repo.root().join("menu.txt")).unwrap();
        // `trim_end` : Git peut écrire des fins de ligne Windows (`\r\n`).
        assert_eq!(content.trim_end(), "Menu du jour : salade");
    }

    #[test]
    fn abandonner_la_fusion_remet_tout_comme_avant() {
        let mut ws = conflict_workspace("abandon");
        ws.merge("f1");
        ws.wait_until_idle();
        ws.merge_abort();
        ws.wait_until_idle();
        assert!(ws.merge.is_none());
        let content = std::fs::read_to_string(ws.repo.root().join("menu.txt")).unwrap();
        assert_eq!(content.trim_end(), "Menu du jour : pizza");
    }

    #[test]
    fn voyager_dans_les_versions_d_un_fichier() {
        let mut ws = conflict_workspace("versions-fichier");
        assert!(ws.tracked.contains(&"menu.txt".to_string()));
        ws.open_file_history("menu.txt");
        ws.wait_until_idle();
        assert_eq!(ws.page, Page::FileHistory);
        let view = ws.file_view.clone().expect("versions lues");
        assert_eq!(view.versions.len(), 2);
        assert_eq!(view.selected, 1, "on commence sur la plus récente");
        let added: Vec<&str> = view
            .diff
            .iter()
            .filter(|l| l.kind == rewind_core::DiffLineKind::Added)
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(added, ["Menu du jour : pizza"]);

        // Recul d'une version, fichier entier.
        ws.show_file_version(0, None, true);
        ws.wait_until_idle();
        let view = ws.file_view.clone().unwrap();
        assert_eq!(view.content.trim_end(), "Menu du jour");

        // Revenir à cette version : seul le fichier change, et c'est annulable.
        ws.restore_file_version("menu.txt", &view.versions[0]);
        ws.wait_until_idle();
        let content = std::fs::read_to_string(ws.repo.root().join("menu.txt")).unwrap();
        assert_eq!(content.trim_end(), "Menu du jour");
        assert_eq!(ws.timeline.len(), 1);
    }

    #[test]
    fn un_fichier_jamais_commite_n_a_pas_de_versions() {
        let mut ws = conflict_workspace("sans-versions");
        std::fs::write(ws.repo.root().join("nouveau.txt"), "x").unwrap();
        ws.open_file_history("nouveau.txt");
        ws.wait_until_idle();
        assert!(ws.file_view.is_none());
        assert!(ws
            .notice
            .as_ref()
            .is_some_and(|n| !n.ok && n.text.contains("jamais")));
    }

    /// Une recherche démarrée sur le bac à sable, prête à être pilotée.
    pub(crate) fn sandbox_bisect(name: &str) -> Workspace {
        let mut ws = clean_sandbox(name);
        start_bisect(&mut ws);
        ws
    }

    /// Le bac à sable, travail en cours rangé : la recherche exige un dossier propre.
    fn clean_sandbox(name: &str) -> Workspace {
        let ws = sandbox_workspace(name);
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(ws.repo.root())
            .args(["stash", "-q", "-u"])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        ws
    }

    /// Démarre la recherche à partir de « Calcul du panier », la dernière version
    /// du bac à sable où le panier était juste.
    fn start_bisect(ws: &mut Workspace) {
        ws.go_to(Page::Bisect);
        ws.wait_until_idle();
        let good = ws
            .good_versions
            .iter()
            .find(|v| v.subject == "Calcul du panier")
            .expect("version proposée")
            .commit
            .clone();
        ws.bisect_start(&good);
        ws.wait_until_idle();
        assert!(matches!(ws.bisect, Some(BisectStep::Testing { .. })));
    }

    #[test]
    fn le_mode_automatique_trouve_le_commit_fautif() {
        let mut ws = clean_sandbox("bisect-auto");
        start_bisect(&mut ws);
        ws.bisect_run();
        ws.wait_until_idle();
        let Some(BisectStep::Found(culprit)) = ws.bisect.clone() else {
            panic!("coupable attendu, obtenu {:?}", ws.bisect);
        };
        assert_eq!(culprit.subject, "Optimisation du calcul du panier");
        // La relecture suivante ne doit pas effacer le résultat.
        ws.refresh();
        assert!(matches!(ws.bisect, Some(BisectStep::Found(_))));

        // Ses fichiers s'ouvrent sur la version du coupable.
        ws.open_file_history_at("panier.js", Some(&culprit.commit));
        ws.wait_until_idle();
        let view = ws.file_view.clone().unwrap();
        assert_eq!(view.versions[view.selected].commit, culprit.commit);

        ws.close_bisect();
        assert!(ws.bisect.is_none());
    }

    #[test]
    fn repondre_a_la_main_jusqu_au_coupable() {
        let mut ws = clean_sandbox("bisect-main");
        start_bisect(&mut ws);
        // Toujours « cassé » : le coupable est le premier commit après la bonne version.
        for _ in 0..10 {
            if !matches!(ws.bisect, Some(BisectStep::Testing { .. })) {
                break;
            }
            ws.bisect_mark(false);
            ws.wait_until_idle();
        }
        let Some(BisectStep::Found(culprit)) = ws.bisect.clone() else {
            panic!("coupable attendu");
        };
        assert_eq!(culprit.subject, "Liste des produits");
    }

    #[test]
    fn abandonner_la_recherche_revient_au_depart() {
        let mut ws = clean_sandbox("bisect-abandon");
        let head = ws.repo.run(&["rev-parse", "HEAD"]).unwrap();
        start_bisect(&mut ws);
        ws.bisect_abort();
        ws.wait_until_idle();
        assert!(ws.bisect.is_none());
        assert_eq!(ws.repo.run(&["rev-parse", "HEAD"]).unwrap(), head);
        assert_eq!(ws.repo.current_branch().as_deref(), Some("main"));
    }

    #[test]
    fn assembler_deux_versions_dans_une_branche_d_essai() {
        let mut ws = clean_sandbox("assemblage");
        ws.start_assembly("connexion");
        ws.wait_until_idle();
        assert_eq!(ws.page, Page::Assemble);
        // connexion v1 : le formulaire, sans la vérification du mot de passe (v2).
        let v1 = ws.assembly.versions[0]
            .iter()
            .position(|v| v.subject == "Formulaire de connexion")
            .unwrap();
        ws.assembly_choose_version(0, v1);
        ws.assembly_choose_branch(1, "couleurs");
        ws.wait_until_idle();
        let last = ws.assembly.versions[1].len() - 1;
        ws.assembly_choose_version(1, last);
        ws.wait_until_idle();
        assert!(ws.assembly.preview.is_some(), "aperçu calculé");
        assert!(ws
            .assembly
            .name
            .starts_with("essai-connexion-v1-couleurs-v"));

        let name = ws.assembly.name.clone();
        ws.assemble();
        ws.wait_until_idle();
        assert_eq!(ws.repo.current_branch(), Some(name.clone()));
        assert_eq!(ws.selected_branch, Some(name));
        let root = ws.repo.root().to_path_buf();
        assert!(root.join("connexion.html").exists(), "connexion v1 est là");
        assert!(!root.join("connexion.js").exists(), "mais pas sa v2");
        assert_eq!(
            ws.timeline.len(),
            1,
            "une seule action, annulable d'un coup"
        );
    }

    /// Le dépôt des conflits, plus une branche `f2` partie de l'ancien menu, qui
    /// ajoute un dessert (aucun conflit avec `main`). On est sur `f2`.
    pub(crate) fn rebase_workspace(name: &str) -> Workspace {
        let ws = conflict_workspace(name);
        let root = ws.repo.root().to_path_buf();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["-c", "user.name=Test", "-c", "user.email=test@exemple.fr"])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["switch", "-q", "-c", "f2", "main~1"]);
        std::fs::write(root.join("dessert.txt"), "Tarte\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "Dessert"]);
        Workspace::new(Repo::discover(&root).unwrap())
    }

    #[test]
    fn rebaser_la_branche_actuelle_apres_un_apercu() {
        let mut ws = rebase_workspace("rebase");
        ws.ask_rebase("main");
        let Some(Dialog::Rebase { preview }) = &ws.dialog else {
            panic!("aperçu attendu");
        };
        assert_eq!(preview.commits, ["Dessert"]);
        assert!(preview.likely_conflicts.is_empty());

        ws.dialog = None;
        ws.rebase("main");
        ws.wait_until_idle();
        assert!(ws.notice.as_ref().is_some_and(|n| n.ok));
        let root = ws.repo.root();
        let menu = std::fs::read_to_string(root.join("menu.txt")).unwrap();
        assert_eq!(
            menu.trim_end(),
            "Menu du jour : pizza",
            "parti du dernier main"
        );
        assert!(root.join("dessert.txt").exists());
        assert_eq!(ws.timeline.len(), 1, "annulable");
    }

    #[test]
    fn un_rebase_qui_coincerait_ne_touche_a_rien() {
        let mut ws = conflict_workspace("rebase-conflit");
        // Une copie du chemin : la closure n'emprunte donc pas `ws`, qu'on modifie après.
        let root = ws.repo.root().to_path_buf();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .output()
                .unwrap()
        };
        git(&["switch", "-q", "f1"]);
        let before = git(&["rev-parse", "HEAD"]).stdout;
        ws.rebase("main");
        ws.wait_until_idle();
        assert!(ws.notice.as_ref().is_some_and(|n| !n.ok), "refusé");
        assert_eq!(git(&["rev-parse", "HEAD"]).stdout, before);
        assert!(ws.merge.is_none());
    }

    /// Ouvre un onglet de la chronologie et attend son contenu.
    fn open_tab(ws: &mut Workspace, tab: TimelineTab) {
        ws.go_to(Page::Timeline);
        ws.set_timeline_tab(tab);
        ws.wait_until_idle();
    }

    #[test]
    fn retrouver_un_commit_perdu_dans_l_historique_git() {
        let mut ws = clean_sandbox("historique");
        open_tab(&mut ws, TimelineTab::Git);
        // Le bac à sable a effacé « Bannière de promotion » avec un reset --hard.
        let lost = ws
            .git_history
            .iter()
            .find(|e| e.lost)
            .cloned()
            .expect("commit perdu signalé");
        ws.ask_reset(lost.clone());
        assert!(matches!(ws.dialog, Some(Dialog::Reset { .. })));
        ws.dialog = None;

        ws.reset_to_commit(&lost.commit);
        ws.wait_until_idle();
        assert!(
            ws.repo.root().join("promo.html").exists(),
            "commit récupéré"
        );
        assert_eq!(ws.timeline.len(), 1, "annulable");
    }

    #[test]
    fn reprendre_un_fichier_depuis_une_sauvegarde_auto() {
        let mut ws = sandbox_workspace("sauvegardes");
        // Premier `tick` : la sauvegarde dans l'ombre du travail en cours.
        ws.tick();
        ws.wait_until_idle();
        open_tab(&mut ws, TimelineTab::Saves);
        let save = ws.saves.first().cloned().expect("une sauvegarde");

        // Catastrophe : le travail en cours sur index.html est écrasé.
        let root = ws.repo.root().to_path_buf();
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["checkout", "--", "index.html"])
            .status()
            .unwrap()
            .success();
        assert!(ok);

        ws.restore_file_from_save(&save, "index.html");
        ws.wait_until_idle();
        let content = std::fs::read_to_string(root.join("index.html")).unwrap();
        assert!(content.contains("Bienvenue chez nous"), "travail retrouvé");
    }

    #[test]
    fn une_branche_supprimee_ressort_de_la_corbeille() {
        let mut ws = conflict_workspace("corbeille");
        let root = ws.repo.root().to_path_buf();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        // Du travail non commité sur une branche « essai », sauvegardé dans son ombre.
        git(&["switch", "-q", "-c", "essai"]);
        std::fs::write(root.join("idee.txt"), "une idée\n").unwrap();
        ws.tick();
        ws.wait_until_idle();
        std::fs::remove_file(root.join("idee.txt")).unwrap();
        git(&["switch", "-q", "main"]);

        ws.delete_branch("essai");
        ws.wait_until_idle();
        ws.repo.sweep_shadows(unix_now()).unwrap();
        open_tab(&mut ws, TimelineTab::Trash);
        let entry = ws.trash.first().cloned().expect("ombre en corbeille");
        assert_eq!(entry.branch, "essai");

        ws.keep_shadow(&entry);
        ws.wait_until_idle();
        assert!(ws.trash.first().is_some_and(|e| e.kept), "gardée");

        let entry = ws.trash.first().cloned().unwrap();
        ws.restore_branch_from_trash(&entry);
        ws.wait_until_idle();
        assert!(ws
            .tree
            .iter()
            .any(|n| n.branch.name == "essai" && n.archived.is_none()));
    }
}
