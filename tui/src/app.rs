//! État de l'application et réaction aux touches et à la souris.
//! Ce fichier ne dessine rien : c'est le rôle de `ui.rs`.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use rewind_core::{
    default_backup_dir, BisectStep, BranchNode, DiffLine, FileEntry, FileVersion, GitError,
    GitHistoryEntry, JournalEntry, MergeKind, MergePreview, MergeState, PushPreview, RebasePreview,
    Repo, RepoStatus, RestorePreview, RevertPreview, ShadowSave, Side, TrashEntry, Version,
};

/// Nombre de versions proposées comme « dernière version qui marchait ».
const PICK_GOOD_LIMIT: usize = 100;

/// Nombre maximum de versions affichées dans l'historique d'un fichier.
const FILE_VERSIONS_LIMIT: usize = 200;

/// Ce que fait un clic sur une zone de l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickAction {
    /// Un bouton : comme appuyer sur cette touche.
    Key(KeyCode),
    /// Un fichier dans un panneau.
    FileRow { panel: Panel, index: usize },
    /// Une ligne de la liste principale de la vue (chronologie, versions, conflits).
    ListRow(usize),
    /// Une entrée du menu ou de la liste de choix ouverte.
    MenuRow(usize),
    /// Un onglet de la chronologie.
    Tab(TimelineTab),
}

/// Une zone cliquable, enregistrée à chaque dessin de l'écran.
#[derive(Debug, Clone, Copy)]
pub struct Clickable {
    pub area: Rect,
    pub action: ClickAction,
}

/// Vrai si le point (colonne, ligne) est dans la zone.
fn contains(area: Rect, column: u16, row: u16) -> bool {
    column >= area.x && column < area.x + area.width && row >= area.y && row < area.y + area.height
}

/// L'heure actuelle en secondes Unix.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// Délai entre deux rafraîchissements automatiques.
const AUTO_REFRESH: Duration = Duration::from_secs(2);

/// Nombre maximum de versions affichées pour une branche.
const VERSIONS_LIMIT: usize = 50;

/// Nombre maximum d'entrées affichées dans l'historique Git.
const GIT_HISTORY_LIMIT: usize = 100;

/// Les trois panneaux de fichiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Staged,
    Unstaged,
    Untracked,
}

impl Panel {
    pub const ALL: [Panel; 3] = [Panel::Staged, Panel::Unstaged, Panel::Untracked];

    fn index(self) -> usize {
        // Position du panneau dans `ALL`.
        self as usize
    }

    fn next(self) -> Panel {
        Panel::ALL[(self.index() + 1) % 3]
    }

    fn previous(self) -> Panel {
        Panel::ALL[(self.index() + 2) % 3]
    }
}

/// L'écran affiché au centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Les trois panneaux de fichiers.
    Files,
    /// La liste de toutes les actions passées.
    Timeline,
    /// La carte des branches et leurs versions.
    Tree,
    /// La recherche du commit fautif.
    Bisect,
    /// La résolution des conflits d'une fusion en cours.
    Conflicts,
    /// L'historique d'un seul fichier.
    FileHistory,
}

/// Les onglets de la chronologie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineTab {
    /// Les actions faites avec rewind (annulables).
    Actions,
    /// Tous les déplacements de HEAD, même hors de rewind (reflog).
    Git,
    /// Les sauvegardes automatiques de la branche actuelle (son ombre).
    Saves,
    /// Les ombres des branches supprimées.
    Trash,
}

impl TimelineTab {
    pub const ALL: [TimelineTab; 4] = [
        TimelineTab::Actions,
        TimelineTab::Git,
        TimelineTab::Saves,
        TimelineTab::Trash,
    ];

    fn next(self) -> TimelineTab {
        TimelineTab::ALL[(self as usize + 1) % TimelineTab::ALL.len()]
    }
}

/// Délai entre deux sauvegardes automatiques (seulement si quelque chose a changé).
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(30);

/// Nombre maximum de sauvegardes automatiques affichées.
const SAVES_LIMIT: usize = 200;

/// Les entrées du menu d'une branche.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    Switch,
    Pull,
    Push,
    /// Trouver le commit qui a cassé quelque chose (branche actuelle).
    Bisect,
    Create,
    Rename,
    Delete,
    /// Fusionner cette branche dans la branche actuelle, après un aperçu.
    Merge,
    /// Recréer une branche supprimée (fantôme) sur son dernier commit.
    Recreate,
    /// Retirer une branche supprimée de la carte.
    Forget,
    /// Assembler une version de cette branche avec une version d'une autre.
    Assemble,
    /// Rejouer les commits de la branche actuelle par-dessus celle-ci.
    Rebase,
}

impl MenuItem {
    /// Entrées proposées pour une branche. On ne quitte ni ne supprime la branche
    /// actuelle ; pull et push ne concernent que la branche actuelle.
    pub fn for_branch(is_current: bool, archived: bool) -> Vec<MenuItem> {
        // Une branche supprimée (fantôme) : seulement la recréer ou l'oublier.
        if archived {
            return vec![MenuItem::Recreate, MenuItem::Forget];
        }
        let mut items = Vec::new();
        if is_current {
            items.extend([MenuItem::Pull, MenuItem::Push, MenuItem::Bisect]);
        } else {
            items.push(MenuItem::Switch);
        }
        items.extend([MenuItem::Create, MenuItem::Rename, MenuItem::Assemble]);
        if !is_current {
            // Fusionner cette branche dans la branche actuelle (pas dans elle-même).
            items.extend([MenuItem::Delete, MenuItem::Merge, MenuItem::Rebase]);
        }
        items
    }
}

/// Ce que l'utilisateur est en train de saisir.
#[derive(Debug, Clone, PartialEq)]
pub enum InputKind {
    Commit,
    CreateBranch {
        from: String,
    },
    RenameBranch {
        old: String,
    },
    /// Commande de test pour la recherche automatique du commit fautif.
    BisectCommand,
    /// Nom de la branche d'essai d'un assemblage.
    AssemblyName {
        draft: AssemblyDraft,
    },
}

/// Ce que l'utilisateur est en train de faire.
pub enum Mode {
    /// Navigation normale dans le HUD.
    Normal,
    /// Saisie de texte (message de commit, nom de branche…).
    Input { kind: InputKind, text: String },
    /// Menu d'actions d'une branche.
    BranchMenu {
        branch: String,
        items: Vec<MenuItem>,
        selected: usize,
    },
    /// Confirmation avant d'annuler la dernière action.
    ConfirmUndo { description: String },
    /// Confirmation avant de revenir à un point de la chronologie, avec l'aperçu.
    ConfirmRewind {
        entry: JournalEntry,
        /// Nombre d'actions qui seront défaites.
        steps: usize,
        preview: RestorePreview,
    },
    /// Confirmation avant de supprimer une branche.
    ConfirmDelete { branch: String },
    /// Confirmation avant d'envoyer des commits (non annulable), avec l'aperçu.
    ConfirmPush { preview: PushPreview },
    /// Menu d'une entrée de l'historique Git.
    HistoryMenu {
        entry: GitHistoryEntry,
        selected: usize,
    },
    /// Confirmation avant de ramener la branche sur un commit, avec l'aperçu.
    ConfirmReset {
        entry: GitHistoryEntry,
        preview: RestorePreview,
    },
    /// Menu d'une sauvegarde automatique.
    SaveMenu { save: ShadowSave, selected: usize },
    /// Choix du fichier à restaurer seul depuis une sauvegarde.
    PickFile {
        save: ShadowSave,
        files: Vec<String>,
        selected: usize,
    },
    /// Confirmation avant de restaurer tout le dossier depuis une sauvegarde.
    ConfirmShadow {
        save: ShadowSave,
        preview: RestorePreview,
    },
    /// Menu d'une ombre de la corbeille.
    TrashMenu { entry: TrashEntry, selected: usize },
    /// Confirmation avant une fusion, avec l'aperçu.
    ConfirmMerge { preview: MergePreview },
    /// Confirmation avant d'abandonner une fusion en cours.
    ConfirmAbortMerge,
    /// Assemblage de versions : choix pas à pas (version, branche, version).
    AssemblePick {
        stage: AssembleStage,
        draft: AssemblyDraft,
        options: Vec<AssembleOption>,
        selected: usize,
    },
    /// Confirmation avant un rebase, avec l'aperçu.
    ConfirmRebase { preview: RebasePreview },
    /// Annuler retirerait des commits déjà envoyés : on propose de les défaire par
    /// un commit inverse (revert) à la place.
    ConfirmRevert {
        commits: Vec<String>,
        preview: RevertPreview,
    },
    /// Confirmation avant l'assemblage, avec l'aperçu.
    ConfirmAssembly {
        draft: AssemblyDraft,
        name: String,
        preview: MergePreview,
    },
    /// Confirmation avant de remettre un fichier à une ancienne version.
    ConfirmFileRestore { path: String, version: FileVersion },
    /// Choix de la dernière version qui marchait, avant la recherche du commit fautif.
    PickGood {
        versions: Vec<Version>,
        selected: usize,
    },
}

/// Entrées du menu d'une ligne de l'historique Git.
pub const HISTORY_MENU: [&str; 2] = [
    "+  Créer une branche sur ce commit (ne touche à rien)",
    "↺  Ramener la branche actuelle ici (annulable)",
];

/// Entrées du menu d'une sauvegarde automatique.
pub const SAVE_MENU: [&str; 2] = [
    "↺  Restaurer tout le dossier (aperçu, annulable)",
    "◆  Restaurer un seul fichier…",
];

/// Entrées du menu d'une ombre de la corbeille.
pub const TRASH_MENU: [&str; 3] = [
    "⎇  Recréer la branche sur son dernier commit",
    "↺  Restaurer ses fichiers ici (aperçu, annulable)",
    "★  Garder cette ombre au-delà de 7 jours",
];

/// Les étapes du choix d'un assemblage de versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssembleStage {
    /// Quelle version de la première branche ?
    FirstVersion,
    /// Avec quelle autre branche ?
    SecondBranch,
    /// Quelle version de cette autre branche ?
    SecondVersion,
}

/// Une ligne proposée pendant le choix : ce qu'on affiche, la valeur choisie
/// (un commit ou un nom de branche) et un libellé court (« f1 v2 »).
#[derive(Debug, Clone, PartialEq)]
pub struct AssembleOption {
    pub display: String,
    pub value: String,
    pub label: String,
}

/// Ce qui a déjà été choisi pour l'assemblage.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AssemblyDraft {
    pub first_branch: String,
    /// (commit, libellé) de la première version.
    pub first: Option<(String, String)>,
    pub second_branch: Option<String>,
    pub second: Option<(String, String)>,
}

/// Opération longue en attente (réseau, recherche automatique). Elle peut prendre
/// plusieurs secondes : on affiche d'abord « en cours… », puis la boucle principale
/// la lance après avoir dessiné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkOp {
    Fetch,
    Pull,
    Push,
    /// Recherche automatique du commit fautif avec cette commande de test.
    BisectRun(String),
}

/// Message temporaire affiché en bas de l'écran.
pub enum Flash {
    Success(String),
    Error(String),
}

pub struct App {
    pub repo: Repo,
    /// Dernier statut lu (`None` tant qu'aucune lecture n'a réussi).
    pub status: Option<RepoStatus>,
    /// Journal des actions, de la plus RÉCENTE à la plus ancienne.
    pub timeline: Vec<JournalEntry>,
    /// Arbre des branches, dans l'ordre d'affichage.
    pub tree: Vec<BranchNode>,
    /// Versions de la branche sélectionnée dans l'arbre.
    pub versions: Vec<Version>,
    pub flash: Option<Flash>,
    pub mode: Mode,
    pub view: View,
    /// Panneau sélectionné.
    pub focus: Panel,
    /// Ligne sélectionnée dans chaque panneau.
    pub selected: [usize; 3],
    /// Ligne sélectionnée dans la chronologie.
    pub timeline_selected: usize,
    /// Onglet affiché dans la chronologie.
    pub timeline_tab: TimelineTab,
    /// Historique Git (reflog), du plus récent au plus ancien.
    pub git_history: Vec<GitHistoryEntry>,
    /// Ligne sélectionnée dans l'historique Git.
    pub git_selected: usize,
    /// Sauvegardes automatiques de la branche actuelle, les plus récentes d'abord.
    pub saves: Vec<ShadowSave>,
    pub saves_selected: usize,
    /// Ombres en corbeille (ou gardées).
    pub trash: Vec<TrashEntry>,
    pub trash_selected: usize,
    /// Branches qui ont une ombre (affichées « · ombre » dans l'arbre).
    pub shadows: Vec<String>,
    /// Date de la dernière sauvegarde automatique de la branche actuelle.
    pub last_save: Option<u64>,
    /// Où copier les sauvegardes hors du dépôt (`None` : pas de copie).
    pub backup: Option<PathBuf>,
    /// Nombre de sauvegardes retrouvées hors du dépôt, absentes d'ici (dépôt recloné).
    pub missing_backups: usize,
    /// Recherche du commit fautif : l'étape en cours, ou le résultat.
    pub bisect: Option<BisectStep>,
    /// Fusion en cours avec des conflits à résoudre.
    pub merge: Option<MergeState>,
    /// Fichier en conflit sélectionné.
    pub conflict_selected: usize,
    /// Historique d'un fichier : son chemin, ses versions (de la plus ancienne à la
    /// plus récente), la version choisie et ce qu'elle a changé.
    pub history_path: Option<String>,
    pub file_versions: Vec<FileVersion>,
    pub version_selected: usize,
    pub version_diff: Vec<DiffLine>,
    /// Version de référence pour comparer deux versions (touche c), sinon None :
    /// on montre alors ce que la version choisie a changé par rapport à la précédente.
    pub compare_base: Option<usize>,
    last_autosave: Option<Instant>,
    /// Ligne sélectionnée dans l'arbre.
    pub tree_selected: usize,
    /// Zone où l'arbre a été dessiné, pour savoir sur quelle ligne on clique.
    /// `Cell` permet de la mettre à jour pendant le dessin, qui n'a qu'un accès en lecture.
    pub tree_area: Cell<Rect>,
    /// Les zones cliquables du dernier dessin (refaites à chaque fois).
    /// `RefCell` : on les remplit pendant le dessin, qui n'a qu'un accès en lecture.
    pub clickables: RefCell<Vec<Clickable>>,
    /// Opération réseau à lancer au prochain tour de boucle.
    pub pending: Option<NetworkOp>,
    pub should_quit: bool,
    /// Vrai si l'utilisateur veut ouvrir un autre dépôt (touche `o`) en quittant celui-ci.
    pub open_other: bool,
    last_refresh: Instant,
}

impl App {
    pub fn new(repo: Repo) -> Self {
        let mut app = App {
            repo,
            status: None,
            timeline: Vec::new(),
            tree: Vec::new(),
            versions: Vec::new(),
            flash: None,
            mode: Mode::Normal,
            view: View::Files,
            focus: Panel::Unstaged,
            selected: [0; 3],
            timeline_selected: 0,
            timeline_tab: TimelineTab::Actions,
            git_history: Vec::new(),
            git_selected: 0,
            saves: Vec::new(),
            saves_selected: 0,
            trash: Vec::new(),
            trash_selected: 0,
            shadows: Vec::new(),
            last_save: None,
            // Les tests n'écrivent jamais dans le dossier de l'utilisateur : pas de copie.
            backup: if cfg!(test) {
                None
            } else {
                default_backup_dir()
            },
            missing_backups: 0,
            bisect: None,
            merge: None,
            conflict_selected: 0,
            history_path: None,
            file_versions: Vec::new(),
            version_selected: 0,
            version_diff: Vec::new(),
            compare_base: None,
            last_autosave: None,
            tree_selected: 0,
            tree_area: Cell::new(Rect::default()),
            clickables: RefCell::new(Vec::new()),
            pending: None,
            should_quit: false,
            open_other: false,
            last_refresh: Instant::now(),
        };
        app.refresh();
        // Une recherche du commit fautif était en cours : on la reprend.
        if let Ok(Some(step)) = app.repo.bisect_current() {
            app.bisect = Some(step);
            app.view = View::Bisect;
        }
        app
    }

    /// Description de la dernière action, s'il y en a une.
    pub fn last_action(&self) -> Option<&str> {
        self.timeline.first().map(|e| e.description.as_str())
    }

    /// Fichiers affichés dans un panneau.
    pub fn files(&self, panel: Panel) -> Vec<&FileEntry> {
        let Some(status) = &self.status else {
            return Vec::new();
        };
        match panel {
            Panel::Staged => status.staged().collect(),
            Panel::Unstaged => status.unstaged().collect(),
            Panel::Untracked => status.untracked().collect(),
        }
    }

    /// Branche sélectionnée dans l'arbre.
    pub fn selected_branch(&self) -> Option<&BranchNode> {
        self.tree.get(self.tree_selected)
    }

    /// Relit l'état du dépôt et le journal (et l'arbre, s'il est affiché).
    pub fn refresh(&mut self) {
        match self.repo.status() {
            Ok(status) => self.status = Some(status),
            // On garde l'ancien statut affiché et on signale l'erreur.
            Err(e) => self.flash = Some(Flash::Error(e.to_string())),
        }
        if let Ok(mut journal) = self.repo.journal() {
            journal.reverse();
            self.timeline = journal;
        }
        // Une fusion avec des conflits est en cours (lancée par rewind, par un pull,
        // ou même hors de rewind) : on affiche la vue de résolution.
        self.merge = self.repo.merge_state().ok().flatten();
        match (&self.merge, self.view) {
            (Some(merge), _) => {
                self.view = View::Conflicts;
                self.conflict_selected = self
                    .conflict_selected
                    .min(merge.conflicts.len().saturating_sub(1));
            }
            (None, View::Conflicts) => self.view = View::Files,
            (None, _) => {}
        }
        // L'arbre demande plusieurs appels à Git : on ne le relit que s'il est visible.
        if self.view == View::Tree {
            self.refresh_tree();
        }
        if self.view == View::Timeline {
            match self.timeline_tab {
                TimelineTab::Actions => {}
                TimelineTab::Git => {
                    self.git_history = self.repo.git_history(GIT_HISTORY_LIMIT).unwrap_or_default();
                }
                TimelineTab::Saves => {
                    self.saves = match self.repo.current_branch() {
                        Some(branch) => self
                            .repo
                            .shadow_saves(&branch, SAVES_LIMIT)
                            .unwrap_or_default(),
                        None => Vec::new(),
                    };
                }
                TimelineTab::Trash => {
                    self.trash = self.repo.trash().unwrap_or_default();
                    self.missing_backups = self
                        .backup
                        .as_deref()
                        .and_then(|base| self.repo.missing_backups(base).ok())
                        .map_or(0, |missing| missing.len());
                }
            }
        }
        self.git_selected = self
            .git_selected
            .min(self.git_history.len().saturating_sub(1));
        self.saves_selected = self.saves_selected.min(self.saves.len().saturating_sub(1));
        self.trash_selected = self.trash_selected.min(self.trash.len().saturating_sub(1));

        // Si des éléments ont disparu, la sélection ne doit pas dépasser la liste.
        for panel in Panel::ALL {
            let count = self.files(panel).len();
            let selected = &mut self.selected[panel.index()];
            *selected = (*selected).min(count.saturating_sub(1));
        }
        self.timeline_selected = self
            .timeline_selected
            .min(self.timeline.len().saturating_sub(1));
        self.last_refresh = Instant::now();
    }

    fn refresh_tree(&mut self) {
        match self.repo.branch_tree() {
            Ok(tree) => self.tree = tree,
            Err(e) => self.flash = Some(Flash::Error(e.to_string())),
        }
        self.shadows = self.repo.shadows().unwrap_or_default();
        self.tree_selected = self.tree_selected.min(self.tree.len().saturating_sub(1));
        self.load_versions();
    }

    /// Charge les versions de la branche sélectionnée.
    fn load_versions(&mut self) {
        self.versions = match self.selected_branch() {
            Some(node) => self
                .repo
                .branch_versions(&node.branch.name, VERSIONS_LIMIT)
                .unwrap_or_default(),
            None => Vec::new(),
        };
    }

    /// Appelé à chaque tour de boucle : rafraîchit et sauvegarde si nécessaire.
    pub fn tick(&mut self) {
        if self
            .last_autosave
            .is_none_or(|last| last.elapsed() >= AUTOSAVE_INTERVAL)
        {
            self.autosave();
        }
        if self.last_refresh.elapsed() >= AUTO_REFRESH {
            self.refresh();
        }
    }

    /// Sauvegarde automatique dans l'ombre (si quelque chose a changé), puis
    /// rangement des ombres des branches supprimées dans la corbeille.
    /// Une erreur ici ne doit jamais gêner l'utilisateur : elle est ignorée.
    pub fn autosave(&mut self) {
        // Sauvegarde, corbeille, et copie hors du dépôt : voir `Repo::protect`.
        let _ = self.repo.protect(unix_now(), self.backup.as_deref());
        self.last_save = self
            .repo
            .current_branch()
            .and_then(|branch| self.repo.shadow_saves(&branch, 1).ok())
            .and_then(|saves| saves.first().map(|s| s.timestamp));
        self.last_autosave = Some(Instant::now());
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }
        // `std::mem::replace` sort le mode actuel pour pouvoir le modifier librement.
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => self.on_key_normal(key.code),
            Mode::Input { kind, text } => self.on_key_input(key.code, kind, text),
            Mode::BranchMenu {
                branch,
                items,
                selected,
            } => self.on_key_menu(key.code, branch, items, selected),
            Mode::HistoryMenu { entry, selected } => {
                self.on_key_history_menu(key.code, entry, selected)
            }
            Mode::SaveMenu { save, selected } => self.on_key_save_menu(key.code, save, selected),
            Mode::PickFile {
                save,
                files,
                selected,
            } => self.on_key_pick_file(key.code, save, files, selected),
            Mode::TrashMenu { entry, selected } => {
                self.on_key_trash_menu(key.code, entry, selected)
            }
            Mode::AssemblePick {
                stage,
                draft,
                options,
                selected,
            } => self.on_key_assemble_pick(key.code, stage, draft, options, selected),
            Mode::PickGood { versions, selected } => {
                self.on_key_pick_good(key.code, versions, selected)
            }
            mode @ (Mode::ConfirmUndo { .. }
            | Mode::ConfirmRewind { .. }
            | Mode::ConfirmDelete { .. }
            | Mode::ConfirmPush { .. }
            | Mode::ConfirmReset { .. }
            | Mode::ConfirmShadow { .. }
            | Mode::ConfirmMerge { .. }
            | Mode::ConfirmAbortMerge
            | Mode::ConfirmFileRestore { .. }
            | Mode::ConfirmAssembly { .. }
            | Mode::ConfirmRebase { .. }
            | Mode::ConfirmRevert { .. }) => self.on_key_confirm(key.code, mode),
        }
    }

    /// Déplace une sélection dans un menu de `count` entrées (en boucle).
    fn step(selected: usize, count: usize, code: KeyCode) -> Option<usize> {
        match code {
            KeyCode::Down | KeyCode::Char('j') => Some((selected + 1) % count),
            KeyCode::Up | KeyCode::Char('k') => Some((selected + count - 1) % count),
            _ => None,
        }
    }

    fn on_key_save_menu(&mut self, code: KeyCode, save: ShadowSave, selected: usize) {
        if let Some(selected) = Self::step(selected, SAVE_MENU.len(), code) {
            self.mode = Mode::SaveMenu { save, selected };
            return;
        }
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Enter | KeyCode::Char(' ') => match self.repo.preview_shadow(&save) {
                Ok(preview) if preview.is_empty() => {
                    self.flash = Some(Flash::Success(
                        "Rien à restaurer : ton dossier est déjà dans cet état.".into(),
                    ))
                }
                Ok(preview) if selected == 0 => self.mode = Mode::ConfirmShadow { save, preview },
                Ok(preview) => {
                    let files = preview.changes.into_iter().map(|(_, path)| path).collect();
                    self.mode = Mode::PickFile {
                        save,
                        files,
                        selected: 0,
                    };
                }
                Err(error) => self.flash = Some(Flash::Error(error.to_string())),
            },
            _ => self.mode = Mode::SaveMenu { save, selected },
        }
    }

    fn on_key_pick_file(
        &mut self,
        code: KeyCode,
        save: ShadowSave,
        files: Vec<String>,
        selected: usize,
    ) {
        if files.is_empty() {
            return;
        }
        if let Some(selected) = Self::step(selected, files.len(), code) {
            self.mode = Mode::PickFile {
                save,
                files,
                selected,
            };
            return;
        }
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Enter | KeyCode::Char(' ') => {
                let result = self.repo.restore_file_from_save(&save, &files[selected]);
                self.after_action(result);
            }
            _ => {
                self.mode = Mode::PickFile {
                    save,
                    files,
                    selected,
                }
            }
        }
    }

    fn on_key_trash_menu(&mut self, code: KeyCode, entry: TrashEntry, selected: usize) {
        if let Some(selected) = Self::step(selected, TRASH_MENU.len(), code) {
            self.mode = Mode::TrashMenu { entry, selected };
            return;
        }
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Enter | KeyCode::Char(' ') => match selected {
                0 => {
                    let result = self.repo.restore_branch_from_trash(&entry);
                    self.after_action(result);
                }
                1 => match self.repo.preview_shadow(&entry.save) {
                    Ok(preview) => {
                        self.mode = Mode::ConfirmShadow {
                            save: entry.save,
                            preview,
                        }
                    }
                    Err(error) => self.flash = Some(Flash::Error(error.to_string())),
                },
                _ => {
                    self.flash = Some(match self.repo.keep_shadow(&entry) {
                        Ok(()) => Flash::Success(format!(
                            "✓ L'ombre de {} est gardée, sans limite de durée.",
                            entry.branch
                        )),
                        Err(error) => Flash::Error(error.to_string()),
                    });
                    self.refresh();
                }
            },
            _ => self.mode = Mode::TrashMenu { entry, selected },
        }
    }

    fn on_key_history_menu(&mut self, code: KeyCode, entry: GitHistoryEntry, selected: usize) {
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Down | KeyCode::Up | KeyCode::Char('j') | KeyCode::Char('k') => {
                self.mode = Mode::HistoryMenu {
                    entry,
                    selected: 1 - selected,
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') if selected == 0 => {
                self.mode = Mode::Input {
                    text: format!("recuperation-{}", entry.short),
                    kind: InputKind::CreateBranch { from: entry.short },
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => match self.repo.preview_reset(&entry.commit) {
                Ok(preview) => self.mode = Mode::ConfirmReset { entry, preview },
                Err(error) => self.flash = Some(Flash::Error(error.to_string())),
            },
            _ => self.mode = Mode::HistoryMenu { entry, selected },
        }
    }

    /// Prépare une opération réseau : le message « en cours » s'affiche d'abord.
    fn start_network(&mut self, op: NetworkOp) {
        let message = match op {
            NetworkOp::Fetch => "⏳ Actualisation du distant…",
            NetworkOp::Pull => "⏳ Récupération en cours…",
            NetworkOp::Push => "⏳ Envoi en cours…",
            NetworkOp::BisectRun(_) => "⏳ Recherche automatique : rewind teste chaque version…",
        };
        self.flash = Some(Flash::Success(message.into()));
        self.pending = Some(op);
    }

    /// Lance l'opération réseau en attente (appelé par la boucle principale, après le dessin).
    pub fn run_pending(&mut self) {
        let Some(op) = self.pending.take() else {
            return;
        };
        if let NetworkOp::BisectRun(command) = &op {
            let result = self.repo.bisect_run(command);
            self.after_bisect(result);
            return;
        }
        let journal_before = self.timeline.len();
        let result = match op {
            NetworkOp::Fetch => self.repo.fetch(),
            NetworkOp::Pull => self.repo.pull(),
            NetworkOp::Push => self.repo.push(),
            NetworkOp::BisectRun(_) => unreachable!("traité juste au-dessus"),
        };
        self.refresh();
        let journaled = self.timeline.len() > journal_before;
        self.flash = Some(match (result, op) {
            (Err(error), _) => Flash::Error(error.to_string()),
            // Un pull qui a vraiment changé quelque chose est annulable.
            (Ok(description), NetworkOp::Pull) if journaled => {
                Flash::Success(format!("✓ {description}   (u pour annuler)"))
            }
            (Ok(description), NetworkOp::Push) => {
                Flash::Success(format!("✓ {description}   (un envoi ne s'annule pas)"))
            }
            (Ok(description), _) => Flash::Success(format!("✓ {description}")),
        });
    }

    /// Affiche l'étape suivante de la recherche du commit fautif (ou son résultat).
    fn after_bisect(&mut self, result: Result<BisectStep, GitError>) {
        match result {
            Ok(step) => {
                self.flash = Some(match &step {
                    BisectStep::Testing { .. } => {
                        Flash::Success("Le dossier montre une nouvelle version à tester.".into())
                    }
                    BisectStep::Found(_) => Flash::Success(
                        "✓ Coupable trouvé : tu es revenu à ton point de départ.".into(),
                    ),
                });
                self.bisect = Some(step);
                self.view = View::Bisect;
            }
            Err(error) => self.flash = Some(Flash::Error(error.to_string())),
        }
        self.refresh();
    }

    /// Prépare une étape du choix d'un assemblage : versions d'une branche, ou
    /// liste des autres branches.
    fn open_assemble_stage(&mut self, stage: AssembleStage, draft: AssemblyDraft, branch: &str) {
        let options: Vec<AssembleOption> = match stage {
            AssembleStage::SecondBranch => self
                .tree
                .iter()
                .filter(|n| n.archived.is_none() && n.branch.name != draft.first_branch)
                .map(|n| AssembleOption {
                    display: n.branch.name.clone(),
                    value: n.branch.name.clone(),
                    label: n.branch.name.clone(),
                })
                .collect(),
            AssembleStage::FirstVersion | AssembleStage::SecondVersion => self
                .repo
                .branch_versions(branch, VERSIONS_LIMIT)
                .unwrap_or_default()
                .into_iter()
                .rev() // la plus récente en haut
                .map(|v| AssembleOption {
                    display: format!("v{}  {}  {}", v.number, v.short, v.subject),
                    value: v.commit,
                    label: format!("{branch} v{}", v.number),
                })
                .collect(),
        };
        if options.is_empty() {
            self.flash = Some(Flash::Error(match stage {
                AssembleStage::SecondBranch => "Il faut une autre branche pour assembler.".into(),
                _ => format!("{branch} n'a pas encore de version propre à assembler."),
            }));
            return;
        }
        self.mode = Mode::AssemblePick {
            stage,
            draft,
            options,
            selected: 0,
        };
    }

    fn on_key_assemble_pick(
        &mut self,
        code: KeyCode,
        stage: AssembleStage,
        mut draft: AssemblyDraft,
        options: Vec<AssembleOption>,
        selected: usize,
    ) {
        if let Some(selected) = Self::step(selected, options.len(), code) {
            self.mode = Mode::AssemblePick {
                stage,
                draft,
                options,
                selected,
            };
            return;
        }
        if !matches!(code, KeyCode::Enter | KeyCode::Char(' ')) {
            if !matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
                self.mode = Mode::AssemblePick {
                    stage,
                    draft,
                    options,
                    selected,
                };
            }
            return;
        }
        let choice = options[selected].clone();
        match stage {
            AssembleStage::FirstVersion => {
                draft.first = Some((choice.value, choice.label));
                self.open_assemble_stage(AssembleStage::SecondBranch, draft, "");
            }
            AssembleStage::SecondBranch => {
                draft.second_branch = Some(choice.value.clone());
                self.open_assemble_stage(AssembleStage::SecondVersion, draft, &choice.value);
            }
            AssembleStage::SecondVersion => {
                draft.second = Some((choice.value, choice.label));
                // Nom proposé : « essai-f1-v2-f2-v3 ».
                let name = format!(
                    "essai-{}-{}",
                    draft.first.as_ref().map_or("", |(_, l)| l.as_str()),
                    draft.second.as_ref().map_or("", |(_, l)| l.as_str())
                )
                .replace(' ', "-");
                self.mode = Mode::Input {
                    kind: InputKind::AssemblyName { draft },
                    text: name,
                };
            }
        }
    }

    /// Ouvre l'historique du fichier sélectionné (touche v dans la vue des fichiers).
    fn open_file_history(&mut self) {
        let index = self.selected[self.focus.index()];
        let Some(path) = self.files(self.focus).get(index).map(|f| f.path.clone()) else {
            self.flash = Some(Flash::Error(
                "Choisis d'abord un fichier dans un des panneaux.".into(),
            ));
            return;
        };
        match self.repo.file_history(&path, FILE_VERSIONS_LIMIT) {
            Ok(versions) if versions.is_empty() => {
                self.flash = Some(Flash::Error(format!(
                    "{path} n'a pas encore d'historique : il n'a jamais été commité."
                )))
            }
            Ok(versions) => {
                // On se place sur la version la plus récente.
                self.version_selected = versions.len() - 1;
                self.compare_base = None;
                self.file_versions = versions;
                self.history_path = Some(path);
                self.view = View::FileHistory;
                self.load_version_diff();
            }
            Err(error) => self.flash = Some(Flash::Error(error.to_string())),
        }
    }

    fn load_version_diff(&mut self) {
        let selected = self.file_versions.get(self.version_selected);
        let base = self.compare_base.and_then(|b| self.file_versions.get(b));
        self.version_diff = match (base, selected) {
            // Comparaison entre deux versions choisies.
            (Some(base), Some(selected)) if base != selected => {
                self.repo.file_diff_between(base, selected).ok()
            }
            // Sinon : ce que la version a changé par rapport à la précédente.
            (_, Some(selected)) => self.repo.file_diff(selected).ok(),
            _ => None,
        }
        .unwrap_or_default();
    }

    /// Historique d'un fichier : ← → (ou ↑ ↓) pour voyager, Entrée pour revenir à
    /// la version choisie, Échap pour revenir aux fichiers.
    fn on_key_file_history(&mut self, code: KeyCode) {
        let count = self.file_versions.len();
        match code {
            KeyCode::Left | KeyCode::Up | KeyCode::Char('h') | KeyCode::Char('k') => {
                self.version_selected = self.version_selected.saturating_sub(1);
                self.load_version_diff();
            }
            KeyCode::Right | KeyCode::Down | KeyCode::Char('l') | KeyCode::Char('j') => {
                self.version_selected = (self.version_selected + 1).min(count.saturating_sub(1));
                self.load_version_diff();
            }
            KeyCode::Enter => {
                if let (Some(path), Some(version)) = (
                    self.history_path.clone(),
                    self.file_versions.get(self.version_selected).cloned(),
                ) {
                    self.mode = Mode::ConfirmFileRestore { path, version };
                }
            }
            KeyCode::Char('c') => {
                // Fixe (ou retire) la version de référence pour comparer.
                self.compare_base = match self.compare_base {
                    Some(_) => None,
                    None => Some(self.version_selected),
                };
                self.load_version_diff();
            }
            KeyCode::Esc | KeyCode::Char('v') => self.view = View::Files,
            KeyCode::Char('q') => self.should_quit = true,
            _ => {}
        }
    }

    /// Résolution des conflits : m (ma version), l (leur version), e (corrigé moi-même),
    /// t (terminer), Échap (abandonner).
    fn on_key_conflicts(&mut self, code: KeyCode) {
        let selected = self
            .merge
            .as_ref()
            .and_then(|m| m.conflicts.get(self.conflict_selected))
            .map(|c| c.path.clone());
        let count = self.merge.as_ref().map_or(0, |m| m.conflicts.len());

        let result = match (code, &selected) {
            (KeyCode::Down | KeyCode::Char('j'), _) if count > 0 => {
                self.conflict_selected = (self.conflict_selected + 1) % count;
                return;
            }
            (KeyCode::Up | KeyCode::Char('k'), _) if count > 0 => {
                self.conflict_selected = (self.conflict_selected + count - 1) % count;
                return;
            }
            (KeyCode::Char('m'), Some(path)) => self
                .repo
                .resolve_conflict(path, Side::Ours)
                .map(|()| format!("✓ {path} : ta version est gardée")),
            (KeyCode::Char('l'), Some(path)) => self
                .repo
                .resolve_conflict(path, Side::Theirs)
                .map(|()| format!("✓ {path} : leur version est gardée")),
            (KeyCode::Char('e'), Some(path)) => self
                .repo
                .mark_resolved(path)
                .map(|()| format!("✓ {path} : ta correction est gardée")),
            (KeyCode::Char('t'), _) => {
                let result = self.repo.merge_continue();
                self.after_action(result);
                return;
            }
            (KeyCode::Esc, _) => {
                self.mode = Mode::ConfirmAbortMerge;
                return;
            }
            (KeyCode::Char('q'), _) => {
                self.should_quit = true;
                return;
            }
            _ => return,
        };
        self.flash = Some(match result {
            Ok(message) => Flash::Success(message),
            Err(error) => Flash::Error(error.to_string()),
        });
        self.refresh();
    }

    /// Recherche du commit fautif : o / n pour répondre, a pour le mode automatique.
    fn on_key_bisect(&mut self, code: KeyCode) {
        match &self.bisect {
            Some(BisectStep::Testing { .. }) => match code {
                KeyCode::Char('o') | KeyCode::Char('y') => {
                    let result = self.repo.bisect_mark(true);
                    self.after_bisect(result);
                }
                KeyCode::Char('n') => {
                    let result = self.repo.bisect_mark(false);
                    self.after_bisect(result);
                }
                KeyCode::Char('a') => {
                    self.mode = Mode::Input {
                        kind: InputKind::BisectCommand,
                        text: "cargo test".into(),
                    }
                }
                KeyCode::Esc => {
                    self.flash = Some(match self.repo.bisect_abort() {
                        Ok(()) => Flash::Success(
                            "Recherche abandonnée : tu es revenu à ton point de départ.".into(),
                        ),
                        Err(error) => Flash::Error(error.to_string()),
                    });
                    self.bisect = None;
                    self.view = View::Files;
                    self.refresh();
                }
                KeyCode::Char('q') => self.should_quit = true,
                _ => {}
            },
            // Résultat affiché (ou rien) : n'importe quelle touche de sortie ferme la vue.
            _ => match code {
                KeyCode::Char('q') => self.should_quit = true,
                KeyCode::Enter | KeyCode::Esc | KeyCode::Char(' ') => {
                    self.bisect = None;
                    self.view = View::Files;
                }
                _ => {}
            },
        }
    }

    fn on_key_pick_good(&mut self, code: KeyCode, versions: Vec<Version>, selected: usize) {
        if let Some(selected) = Self::step(selected, versions.len(), code) {
            self.mode = Mode::PickGood { versions, selected };
            return;
        }
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Enter | KeyCode::Char(' ') => {
                let result = self.repo.bisect_start(&versions[selected].commit);
                self.after_bisect(result);
            }
            _ => self.mode = Mode::PickGood { versions, selected },
        }
    }

    /// Ouvre l'aperçu du push, ou explique pourquoi il n'y a rien à envoyer.
    fn ask_push(&mut self) {
        match self.repo.push_preview() {
            Ok(preview) if preview.commits.is_empty() && !preview.sets_upstream => {
                self.flash = Some(Flash::Success(format!(
                    "Rien à envoyer : {} est à jour sur {}.",
                    preview.branch, preview.target
                )))
            }
            Ok(preview) => self.mode = Mode::ConfirmPush { preview },
            Err(error) => self.flash = Some(Flash::Error(error.to_string())),
        }
    }

    /// La souris : utilisée dans l'arbre (clic, clic droit, molette).
    pub fn on_mouse(&mut self, mouse: MouseEvent) {
        // 1. Un clic gauche sur une zone cliquable enregistrée au dernier dessin.
        //    On cherche de la fin vers le début : les fenêtres, dessinées en
        //    dernier, passent devant ce qu'elles recouvrent.
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
            let hit = self
                .clickables
                .borrow()
                .iter()
                .rev()
                .find(|c| contains(c.area, mouse.column, mouse.row))
                .map(|c| c.action);
            if let Some(action) = hit {
                self.on_click(action);
                return;
            }
        }

        // 2. La molette, hors de l'arbre : comme les flèches.
        if self.view != View::Tree {
            match mouse.kind {
                MouseEventKind::ScrollDown => self.on_key(KeyEvent::from(KeyCode::Down)),
                MouseEventKind::ScrollUp => self.on_key(KeyEvent::from(KeyCode::Up)),
                _ => {}
            }
            return;
        }

        // 3. L'arbre : clic, clic droit (menu) et molette.
        if !matches!(self.mode, Mode::Normal) {
            return;
        }
        match mouse.kind {
            MouseEventKind::ScrollDown => self.move_tree_selection(1),
            MouseEventKind::ScrollUp => self.move_tree_selection(-1),
            MouseEventKind::Down(button) => {
                let Some(index) = self.tree_row_at(mouse.column, mouse.row) else {
                    return;
                };
                self.tree_selected = index;
                self.load_versions();
                if button == MouseButton::Right {
                    self.open_branch_menu();
                }
            }
            _ => {}
        }
    }

    /// Ce que fait un clic sur une zone cliquable.
    fn on_click(&mut self, action: ClickAction) {
        match action {
            // Un bouton : exactement comme appuyer sur la touche.
            ClickAction::Key(code) => self.on_key(KeyEvent::from(code)),
            // Un fichier : le premier clic le choisit, le second l'indexe ou le retire.
            ClickAction::FileRow { panel, index } => {
                if !matches!(self.mode, Mode::Normal) {
                    return;
                }
                if self.focus == panel && self.selected[panel.index()] == index {
                    self.toggle_selected();
                } else {
                    self.focus = panel;
                    self.selected[panel.index()] = index;
                }
            }
            // Une ligne de liste : le premier clic la choisit, le second l'ouvre.
            ClickAction::ListRow(index) => {
                if !matches!(self.mode, Mode::Normal) {
                    return;
                }
                match self.view {
                    View::Timeline => {
                        let selected = match self.timeline_tab {
                            TimelineTab::Actions => &mut self.timeline_selected,
                            TimelineTab::Git => &mut self.git_selected,
                            TimelineTab::Saves => &mut self.saves_selected,
                            TimelineTab::Trash => &mut self.trash_selected,
                        };
                        if *selected == index {
                            self.on_key(KeyEvent::from(KeyCode::Enter));
                        } else {
                            *selected = index;
                        }
                    }
                    View::FileHistory => {
                        self.version_selected = index;
                        self.load_version_diff();
                    }
                    View::Conflicts => self.conflict_selected = index,
                    _ => {}
                }
            }
            // Une entrée de menu : on la choisit et on valide.
            ClickAction::MenuRow(index) => {
                match &mut self.mode {
                    Mode::BranchMenu { selected, .. }
                    | Mode::HistoryMenu { selected, .. }
                    | Mode::SaveMenu { selected, .. }
                    | Mode::PickFile { selected, .. }
                    | Mode::TrashMenu { selected, .. }
                    | Mode::AssemblePick { selected, .. }
                    | Mode::PickGood { selected, .. } => *selected = index,
                    _ => return,
                }
                self.on_key(KeyEvent::from(KeyCode::Enter));
            }
            // Un onglet de la chronologie.
            ClickAction::Tab(tab) => {
                if !matches!(self.mode, Mode::Normal) {
                    return;
                }
                self.timeline_tab = tab;
                self.git_selected = 0;
                self.saves_selected = 0;
                self.trash_selected = 0;
                self.refresh();
            }
        }
    }

    /// Ligne de l'arbre sous le pointeur, si le clic tombe dessus.
    fn tree_row_at(&self, column: u16, row: u16) -> Option<usize> {
        let area = self.tree_area.get();
        // L'intérieur du cadre : on retire la bordure (1 caractère de chaque côté).
        let inside = column > area.x
            && column < area.x + area.width.saturating_sub(1)
            && row > area.y
            && row < area.y + area.height.saturating_sub(1);
        if !inside {
            return None;
        }
        // Même calcul de défilement que la liste dessinée : la ligne sélectionnée
        // reste visible, donc la liste commence plus bas si elle est longue.
        let visible = area.height.saturating_sub(2) as usize;
        let offset = (self.tree_selected + 1).saturating_sub(visible);
        let index = offset + (row - area.y - 1) as usize;
        (index < self.tree.len()).then_some(index)
    }

    fn on_key_normal(&mut self, code: KeyCode) {
        // Pendant la recherche du commit fautif, seules ses touches comptent.
        if self.view == View::Bisect {
            self.on_key_bisect(code);
            return;
        }
        // Pareil pendant la résolution des conflits.
        if self.view == View::Conflicts {
            self.on_key_conflicts(code);
            return;
        }
        if self.view == View::FileHistory {
            self.on_key_file_history(code);
            return;
        }
        // Touches communes à toutes les vues.
        match code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                return;
            }
            KeyCode::Char('o') => {
                // Retour à l'écran de choix du dépôt (géré par la boucle de `main.rs`).
                self.open_other = true;
                self.should_quit = true;
                return;
            }
            KeyCode::Char('r') => {
                self.refresh();
                return;
            }
            KeyCode::Char('t') => {
                self.toggle_view(View::Timeline);
                return;
            }
            KeyCode::Char('b') => {
                self.toggle_view(View::Tree);
                return;
            }
            KeyCode::Char('f') => {
                self.start_network(NetworkOp::Fetch);
                return;
            }
            KeyCode::Char('p') => {
                self.start_network(NetworkOp::Pull);
                return;
            }
            KeyCode::Char('P') => {
                self.ask_push();
                return;
            }
            KeyCode::Char('u') => {
                match self.last_action() {
                    Some(description) => {
                        self.mode = Mode::ConfirmUndo {
                            description: description.to_string(),
                        }
                    }
                    None => {
                        self.flash = Some(Flash::Error("Rien à annuler pour l'instant.".into()))
                    }
                }
                return;
            }
            _ => {}
        }

        match self.view {
            View::Files => self.on_key_files(code),
            View::Timeline => self.on_key_timeline(code),
            View::Tree => self.on_key_tree(code),
            View::Bisect => self.on_key_bisect(code),
            View::Conflicts => self.on_key_conflicts(code),
            View::FileHistory => self.on_key_file_history(code),
        }
    }

    /// Affiche une vue, ou revient aux fichiers si elle est déjà affichée.
    fn toggle_view(&mut self, view: View) {
        if self.view == view {
            self.view = View::Files;
            return;
        }
        self.view = view;
        match view {
            View::Timeline => {
                self.timeline_selected = 0;
                self.git_selected = 0;
                self.saves_selected = 0;
                self.trash_selected = 0;
                self.refresh();
            }
            View::Tree => {
                self.refresh_tree();
                // On se place sur la branche actuelle.
                if let Some(i) = self.tree.iter().position(|n| n.branch.is_current) {
                    self.tree_selected = i;
                    self.load_versions();
                }
            }
            View::Files | View::Bisect | View::Conflicts | View::FileHistory => {}
        }
    }

    fn on_key_files(&mut self, code: KeyCode) {
        match code {
            KeyCode::Esc => self.should_quit = true,
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => self.focus = self.focus.next(),
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => {
                self.focus = self.focus.previous()
            }
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Char(' ') | KeyCode::Enter => self.toggle_selected(),
            KeyCode::Char('v') => self.open_file_history(),
            KeyCode::Char('a') => {
                let result = self.repo.stage_all();
                self.after_action(result);
            }
            KeyCode::Char('c') => {
                if self.files(Panel::Staged).is_empty() {
                    self.flash = Some(Flash::Error(
                        "Rien n'est prêt à commit : indexe d'abord des fichiers (espace ou a)."
                            .into(),
                    ));
                } else {
                    self.mode = Mode::Input {
                        kind: InputKind::Commit,
                        text: String::new(),
                    };
                }
            }
            _ => {}
        }
    }

    fn on_key_timeline(&mut self, code: KeyCode) {
        if matches!(code, KeyCode::Tab | KeyCode::BackTab) {
            self.timeline_tab = self.timeline_tab.next();
            self.git_selected = 0;
            self.saves_selected = 0;
            self.trash_selected = 0;
            self.refresh();
            return;
        }
        let (count, selected) = match self.timeline_tab {
            TimelineTab::Actions => (self.timeline.len(), &mut self.timeline_selected),
            TimelineTab::Git => (self.git_history.len(), &mut self.git_selected),
            TimelineTab::Saves => (self.saves.len(), &mut self.saves_selected),
            TimelineTab::Trash => (self.trash.len(), &mut self.trash_selected),
        };
        match code {
            KeyCode::Esc => self.view = View::Files,
            // Corbeille : récupérer les sauvegardes retrouvées hors du dépôt.
            KeyCode::Char('i')
                if self.timeline_tab == TimelineTab::Trash && self.missing_backups > 0 =>
            {
                if let Some(base) = self.backup.clone() {
                    let result = self.repo.import_backups(&base, unix_now());
                    self.after_action(result);
                }
            }
            KeyCode::Down | KeyCode::Char('j') if count > 0 => {
                *selected = (*selected + 1).min(count - 1)
            }
            KeyCode::Up | KeyCode::Char('k') => *selected = selected.saturating_sub(1),
            KeyCode::Enter | KeyCode::Char(' ') => match self.timeline_tab {
                TimelineTab::Actions => self.ask_rewind(),
                TimelineTab::Git => {
                    if let Some(entry) = self.git_history.get(self.git_selected).cloned() {
                        self.mode = Mode::HistoryMenu { entry, selected: 0 };
                    }
                }
                TimelineTab::Saves => {
                    if let Some(save) = self.saves.get(self.saves_selected).cloned() {
                        self.mode = Mode::SaveMenu { save, selected: 0 };
                    }
                }
                TimelineTab::Trash => {
                    if let Some(entry) = self.trash.get(self.trash_selected).cloned() {
                        self.mode = Mode::TrashMenu { entry, selected: 0 };
                    }
                }
            },
            _ => {}
        }
    }

    fn on_key_tree(&mut self, code: KeyCode) {
        match code {
            KeyCode::Esc => self.view = View::Files,
            KeyCode::Down | KeyCode::Char('j') => self.move_tree_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_tree_selection(-1),
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Char('m') => self.open_branch_menu(),
            _ => {}
        }
    }

    fn move_tree_selection(&mut self, delta: isize) {
        let count = self.tree.len();
        if count == 0 {
            return;
        }
        let next = (self.tree_selected as isize + delta).clamp(0, count as isize - 1) as usize;
        if next != self.tree_selected {
            self.tree_selected = next;
            self.load_versions();
        }
    }

    fn open_branch_menu(&mut self) {
        let Some(node) = self.selected_branch() else {
            return;
        };
        self.mode = Mode::BranchMenu {
            branch: node.branch.name.clone(),
            items: MenuItem::for_branch(node.branch.is_current, node.archived.is_some()),
            selected: 0,
        };
    }

    fn on_key_menu(
        &mut self,
        code: KeyCode,
        branch: String,
        items: Vec<MenuItem>,
        mut selected: usize,
    ) {
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Down | KeyCode::Char('j') => {
                selected = (selected + 1) % items.len();
                self.mode = Mode::BranchMenu {
                    branch,
                    items,
                    selected,
                };
            }
            KeyCode::Up | KeyCode::Char('k') => {
                selected = (selected + items.len() - 1) % items.len();
                self.mode = Mode::BranchMenu {
                    branch,
                    items,
                    selected,
                };
            }
            KeyCode::Enter | KeyCode::Char(' ') => match items[selected] {
                MenuItem::Switch => {
                    let result = self.repo.switch_branch(&branch);
                    self.after_action(result);
                }
                MenuItem::Pull => self.start_network(NetworkOp::Pull),
                MenuItem::Push => self.ask_push(),
                MenuItem::Bisect => match self.repo.previous_versions(PICK_GOOD_LIMIT) {
                    Ok(versions) if !versions.is_empty() => {
                        self.mode = Mode::PickGood {
                            versions,
                            selected: 0,
                        }
                    }
                    Ok(_) => {
                        self.flash = Some(Flash::Error(
                            "Il faut au moins deux versions pour chercher un coupable.".into(),
                        ))
                    }
                    Err(error) => self.flash = Some(Flash::Error(error.to_string())),
                },
                MenuItem::Create => {
                    self.mode = Mode::Input {
                        kind: InputKind::CreateBranch { from: branch },
                        text: String::new(),
                    }
                }
                MenuItem::Rename => {
                    self.mode = Mode::Input {
                        text: branch.clone(),
                        kind: InputKind::RenameBranch { old: branch },
                    }
                }
                MenuItem::Delete => self.mode = Mode::ConfirmDelete { branch },
                MenuItem::Rebase => match self.repo.rebase_preview(&branch) {
                    Ok(preview) if preview.up_to_date => {
                        self.flash = Some(Flash::Success(format!(
                            "Rien à rebaser : {} part déjà du dernier commit de {branch}.",
                            preview.branch
                        )))
                    }
                    Ok(preview) => self.mode = Mode::ConfirmRebase { preview },
                    Err(error) => self.flash = Some(Flash::Error(error.to_string())),
                },
                MenuItem::Assemble => {
                    let draft = AssemblyDraft {
                        first_branch: branch.clone(),
                        ..AssemblyDraft::default()
                    };
                    self.open_assemble_stage(AssembleStage::FirstVersion, draft, &branch);
                }
                MenuItem::Recreate => {
                    let result = self.repo.restore_archived(&branch);
                    self.after_action(result);
                }
                MenuItem::Forget => {
                    self.flash = Some(match self.repo.forget_archived(&branch) {
                        Ok(()) => Flash::Success(format!("✓ {branch} est retirée de la carte")),
                        Err(error) => Flash::Error(error.to_string()),
                    });
                    self.refresh();
                }
                MenuItem::Merge => match self.repo.merge_preview(&branch) {
                    Ok(preview) if preview.kind == MergeKind::UpToDate => {
                        self.flash = Some(Flash::Success(format!(
                            "Rien à fusionner : {} contient déjà tout le travail de {branch}.",
                            preview.target
                        )))
                    }
                    Ok(preview) => self.mode = Mode::ConfirmMerge { preview },
                    Err(error) => self.flash = Some(Flash::Error(error.to_string())),
                },
            },
            _ => {
                self.mode = Mode::BranchMenu {
                    branch,
                    items,
                    selected,
                }
            }
        }
    }

    /// Prépare l'aperçu et demande confirmation avant de revenir en arrière.
    fn ask_rewind(&mut self) {
        let Some(entry) = self.timeline.get(self.timeline_selected).cloned() else {
            return;
        };
        let preview = self
            .repo
            .load_snapshot(&entry.snapshot)
            .and_then(|snapshot| self.repo.preview_restore(&snapshot));
        match preview {
            Ok(preview) => {
                self.mode = Mode::ConfirmRewind {
                    entry,
                    steps: self.timeline_selected + 1,
                    preview,
                }
            }
            Err(error) => self.flash = Some(Flash::Error(error.to_string())),
        }
    }

    fn on_key_input(&mut self, code: KeyCode, kind: InputKind, mut text: String) {
        match code {
            KeyCode::Esc => self.flash = Some(Flash::Success("Saisie abandonnée.".into())),
            KeyCode::Enter => {
                let value = text.trim();
                if let InputKind::AssemblyName { draft } = &kind {
                    let (Some((first, first_label)), Some((second, second_label))) =
                        (&draft.first, &draft.second)
                    else {
                        return;
                    };
                    match self
                        .repo
                        .assembly_preview(first, first_label, second, second_label)
                    {
                        Ok(preview) => {
                            self.mode = Mode::ConfirmAssembly {
                                draft: draft.clone(),
                                name: value.to_string(),
                                preview,
                            }
                        }
                        Err(error) => self.flash = Some(Flash::Error(error.to_string())),
                    }
                    return;
                }
                if kind == InputKind::BisectCommand {
                    if value.is_empty() {
                        self.mode = Mode::Input { kind, text };
                    } else {
                        self.start_network(NetworkOp::BisectRun(value.to_string()));
                    }
                    return;
                }
                let result = match &kind {
                    InputKind::Commit => self.repo.commit(value),
                    InputKind::CreateBranch { from } => self.repo.create_branch(value, from),
                    InputKind::RenameBranch { old } => self.repo.rename_branch(old, value),
                    InputKind::BisectCommand | InputKind::AssemblyName { .. } => {
                        unreachable!("traités juste au-dessus")
                    }
                };
                if let (Ok(_), InputKind::CreateBranch { .. } | InputKind::RenameBranch { .. }) =
                    (&result, &kind)
                {
                    // On sélectionne la branche créée ou renommée dans l'arbre.
                    let name = value.to_string();
                    self.after_action(result);
                    if let Some(i) = self.tree.iter().position(|n| n.branch.name == name) {
                        self.tree_selected = i;
                        self.load_versions();
                    }
                    return;
                }
                if result.is_err() {
                    // On garde la saisie pour pouvoir corriger.
                    self.mode = Mode::Input {
                        kind,
                        text: text.clone(),
                    };
                }
                self.after_action(result);
            }
            KeyCode::Backspace => {
                text.pop();
                self.mode = Mode::Input { kind, text };
            }
            KeyCode::Char(c) => {
                text.push(c);
                self.mode = Mode::Input { kind, text };
            }
            _ => self.mode = Mode::Input { kind, text },
        }
    }

    fn on_key_confirm(&mut self, code: KeyCode, mode: Mode) {
        match code {
            KeyCode::Char('o') | KeyCode::Char('y') | KeyCode::Enter => {
                if let Mode::ConfirmPush { .. } = mode {
                    self.start_network(NetworkOp::Push);
                    return;
                }
                let result = match &mode {
                    Mode::ConfirmRewind { entry, .. } => self.repo.rewind_to(entry),
                    Mode::ConfirmDelete { branch } => self.repo.delete_branch(branch),
                    Mode::ConfirmReset { entry, .. } => self.repo.reset_to_commit(&entry.commit),
                    Mode::ConfirmShadow { save, .. } => self.repo.restore_shadow(save),
                    // Avec des conflits, la fusion reste en cours : la vue de
                    // résolution s'ouvre au rafraîchissement.
                    Mode::ConfirmMerge { preview } => {
                        self.repo.merge_with_conflicts(&preview.source)
                    }
                    Mode::ConfirmAssembly { draft, name, .. } => {
                        match (&draft.first, &draft.second) {
                            (Some((first, first_label)), Some((second, second_label))) => {
                                self.repo.assemble(
                                    name,
                                    &draft.first_branch,
                                    first,
                                    first_label,
                                    second,
                                    second_label,
                                )
                            }
                            _ => return,
                        }
                    }
                    Mode::ConfirmRebase { preview } => self.repo.rebase(&preview.onto),
                    Mode::ConfirmRevert { commits, .. } => self.repo.revert_commits(commits),
                    Mode::ConfirmFileRestore { path, version } => {
                        self.repo.restore_file_version(path, version)
                    }
                    Mode::ConfirmAbortMerge => self
                        .repo
                        .merge_abort()
                        .map(|()| "Fusion abandonnée : tout est revenu comme avant".to_string()),
                    _ => self.repo.undo_last(),
                };
                if result.is_ok() {
                    // La nouvelle action vient d'apparaître en haut de la chronologie.
                    self.timeline_selected = 0;
                }
                self.after_action(result);
            }
            KeyCode::Char('n') | KeyCode::Esc => {}
            // Autre touche : on garde la fenêtre de confirmation ouverte.
            _ => self.mode = mode,
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let count = self.files(self.focus).len();
        if count == 0 {
            return;
        }
        let selected = &mut self.selected[self.focus.index()];
        *selected = (*selected as isize + delta).rem_euclid(count as isize) as usize;
    }

    /// Indexe ou retire du commit le fichier sélectionné, selon le panneau.
    fn toggle_selected(&mut self) {
        let index = self.selected[self.focus.index()];
        // `.cloned()` : on copie le fichier pour ne plus emprunter `self`.
        let Some(file) = self.files(self.focus).get(index).cloned().cloned() else {
            return;
        };
        let result = match self.focus {
            Panel::Staged => self.repo.unstage(&file),
            Panel::Unstaged | Panel::Untracked => self.repo.stage(&file),
        };
        self.after_action(result);
    }

    /// Affiche le résultat d'une action puis rafraîchit l'écran.
    fn after_action(&mut self, result: Result<String, GitError>) {
        // Annuler retirerait des commits déjà envoyés : au lieu d'un simple message
        // d'erreur, on propose directement la bonne solution (un commit inverse).
        if let Err(GitError::AlreadyPushed(commits)) = &result {
            if let Ok(preview) = self.repo.preview_revert(commits) {
                self.mode = Mode::ConfirmRevert {
                    commits: commits.clone(),
                    preview,
                };
                self.flash = None;
                self.refresh();
                return;
            }
        }
        self.flash = Some(match result {
            Ok(description) => Flash::Success(format!("✓ {description}   (u pour annuler)")),
            Err(error) => Flash::Error(error.to_string()),
        });
        self.refresh();
        self.focus_non_empty_panel();
    }

    /// Si le panneau actif s'est vidé, passe au suivant qui contient des fichiers.
    fn focus_non_empty_panel(&mut self) {
        if !self.files(self.focus).is_empty() {
            return;
        }
        let mut panel = self.focus;
        for _ in 0..2 {
            panel = panel.next();
            if !self.files(panel).is_empty() {
                self.focus = panel;
                return;
            }
        }
    }
}
