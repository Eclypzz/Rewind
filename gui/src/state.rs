//! L'état de l'application graphique et ses actions.
//! Ce fichier ne dessine rien (c'est `views.rs`) et ne contient aucune logique Git
//! (c'est `rewind-core`) : il fait le lien entre les deux.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rewind_core::{
    create_sandbox, BranchNode, FileEntry, GitError, JournalEntry, MergeKind, MergePreview,
    MergeState, PushPreview, RecentRepos, Repo, RepoStatus, RestorePreview, Side, Version,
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
    merge: Option<MergeState>,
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
        merge: repo.merge_state().ok().flatten(),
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
    /// Le bout « réception » d'un canal : la relecture en cours y déposera son
    /// résultat. `None` quand aucune relecture n'est en cours.
    loading: Option<Receiver<Reading>>,
    /// L'action qui tourne en arrière-plan, s'il y en a une.
    action: Option<Running>,
}

/// Une action lancée en arrière-plan, dont on attend le résultat.
struct Running {
    receiver: Receiver<Result<String, GitError>>,
    on_success: OnSuccess,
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
            loading: None,
            action: None,
        };
        // À l'ouverture, on attend la première lecture : la fenêtre s'affiche remplie.
        workspace.refresh();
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
        // Un canal : `sender` part dans le nouveau fil, `receiver` reste ici.
        let (sender, receiver) = channel();
        // Le fil reçoit ses propres copies (`move`) : il ne peut pas emprunter
        // `self`, qui pourrait disparaître avant lui.
        let repo = self.repo.clone();
        let generation = self.generation;
        let selected = self.selected_branch.clone();
        std::thread::spawn(move || {
            // Si la fenêtre a été fermée entre-temps, l'envoi échoue : sans gravité.
            let _ = sender.send(read_repo(&repo, generation, selected, autosave));
        });
        self.loading = Some(receiver);
    }

    /// Vrai pendant qu'une relecture tourne en arrière-plan.
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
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
        // Une fusion vient de s'arrêter sur des conflits : on montre la page qui
        // les résout. Elle est finie (ou abandonnée) : on quitte cette page.
        match (&self.merge, &reading.merge) {
            (None, Some(_)) => self.page = Page::Conflicts,
            (Some(_), None) if self.page == Page::Conflicts => self.page = Page::Files,
            _ => {}
        }
        self.merge = reading.merge;
        self.selected_branch = reading.selected_branch;
        self.versions = reading.versions;
        if let Some(last_save) = reading.last_save {
            self.last_save = last_save;
        }
        self.last_refresh = Instant::now();
    }

    /// Appelé à chaque image : récupère la relecture finie, ou en lance une
    /// (avec sauvegarde dans l'ombre) quand il est temps. Ne bloque jamais.
    pub fn tick(&mut self) {
        self.poll_action();
        if let Some(receiver) = &self.loading {
            // `try_recv` regarde sans attendre : `Ok` si le résultat est arrivé.
            match receiver.try_recv() {
                Ok(reading) => {
                    self.loading = None;
                    self.apply(reading);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.loading = None,
            }
        }
        let autosave_due = self
            .last_autosave
            .is_none_or(|last| last.elapsed() >= AUTOSAVE);
        // Pas de relecture pendant une action : elle en lancera une en finissant.
        if self.loading.is_none()
            && self.action.is_none()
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
    fn run<F>(&mut self, label: &str, on_success: OnSuccess, action: F)
    where
        F: FnOnce(&Repo) -> Result<String, GitError> + Send + 'static,
    {
        // Une seule action à la fois : deux photos de sécurité simultanées
        // pourraient s'emmêler dans le journal.
        if self.action.is_some() {
            self.notice = Some(Notice {
                ok: false,
                text: "Une action est déjà en cours : attends qu'elle se termine.".to_string(),
            });
            return;
        }
        let (sender, receiver) = channel();
        let repo = self.repo.clone();
        std::thread::spawn(move || {
            let _ = sender.send(action(&repo));
        });
        self.notice = Some(Notice {
            ok: true,
            text: format!("{label}…"),
        });
        self.action = Some(Running {
            receiver,
            on_success,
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
        self.action.is_some()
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

    /// Récupère le résultat de l'action en cours, s'il est arrivé.
    fn poll_action(&mut self) {
        let Some(running) = &self.action else {
            return;
        };
        let result = match running.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            // Le fil s'est arrêté sans répondre (il a planté).
            Err(TryRecvError::Disconnected) => Err(GitError::Io(
                "l'action s'est interrompue avant la fin".to_string(),
            )),
        };
        // `take` sort l'action de l'état (le champ redevient `None`) et nous la donne.
        if let Some(running) = self.action.take() {
            if result.is_ok() {
                match running.on_success {
                    OnSuccess::Nothing => {}
                    OnSuccess::ClearMessage => self.commit_message.clear(),
                    OnSuccess::Select(name) => self.selected_branch = Some(name),
                }
            }
        }
        self.report(result);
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
}
