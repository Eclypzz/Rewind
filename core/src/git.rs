//! Exécution des commandes Git.
//!
//! Choix technique : on appelle le programme `git` installé sur la machine
//! plutôt qu'une bibliothèque. Le comportement est donc identique à celui que
//! l'utilisateur connaît, et l'authentification (SSH, HTTPS) est gérée par Git.

use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::status::RepoStatus;

/// Toutes les erreurs possibles côté Git.
///
/// En Rust, une erreur est une valeur comme une autre : les fonctions qui
/// peuvent échouer renvoient `Result<T, GitError>`, soit `Ok(valeur)`,
/// soit `Err(erreur)`. Le compilateur oblige à traiter les deux cas.
#[derive(Debug)]
pub enum GitError {
    /// Le programme `git` est introuvable sur la machine.
    GitNotFound,
    /// Le dossier donné n'est pas dans un dépôt Git.
    NotARepository(PathBuf),
    /// Git a répondu par une erreur.
    CommandFailed { command: String, stderr: String },
    /// La réponse de Git n'a pas pu être interprétée.
    Parse(String),
    /// rewind refuse l'action, pour protéger le travail de l'utilisateur.
    Refused(String),
    /// Erreur de lecture ou d'écriture d'un fichier.
    Io(String),
    /// Annuler retirerait ces commits, déjà envoyés sur le dépôt distant : la
    /// branche divergerait de lui. La solution : les défaire par un nouveau commit
    /// (`Repo::revert_commits`). Les commits sont listés du plus récent au plus ancien.
    AlreadyPushed(Vec<String>),
}

// `Display` définit comment l'erreur s'affiche pour un humain (avec `{}`).
impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::GitNotFound => {
                write!(f, "Git est introuvable. Installe-le puis relance rewind.")
            }
            GitError::NotARepository(path) => {
                write!(f, "« {} » n'est pas un dépôt Git.", path.display())
            }
            GitError::CommandFailed { command, stderr } => {
                write!(f, "La commande « {command} » a échoué : {stderr}")
            }
            GitError::Parse(detail) => write!(f, "Réponse de Git inattendue : {detail}"),
            GitError::Refused(reason) => write!(f, "{reason}"),
            GitError::Io(detail) => write!(f, "Erreur de fichier : {detail}"),
            GitError::AlreadyPushed(commits) => write!(
                f,
                "{} commit(s) déjà envoyé(s) sur le dépôt distant : les retirer ici ne les \
                 retirerait pas de là-bas, et ta branche divergerait. Défais-les plutôt par \
                 un nouveau commit inverse (revert), puis envoie-le.",
                commits.len()
            ),
        }
    }
}

impl std::error::Error for GitError {}

// Permet d'utiliser `?` sur une erreur de fichier : elle est convertie automatiquement.
impl From<std::io::Error> for GitError {
    fn from(e: std::io::Error) -> Self {
        GitError::Io(e.to_string())
    }
}

/// Prépare le lancement d'un programme (`git`, le shell…) sans fenêtre de console.
///
/// Pourquoi : sous Windows, l'application graphique n'a pas de console. Chaque fois
/// qu'elle lance `git` (plusieurs fois par seconde quand elle relit le dépôt), Windows
/// ouvrirait alors une nouvelle fenêtre de terminal qui se referme aussitôt.
/// L'option `CREATE_NO_WINDOW` le lui interdit. Le terminal (`rewind`) n'y perd rien :
/// rewind lit déjà la sortie de Git par des tuyaux, jamais à l'écran.
///
/// `#[cfg(windows)]` : ce bloc n'est compilé que sous Windows ; ailleurs, la
/// fonction se contente de `Command::new`.
pub(crate) fn hidden_command(program: &str) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        // `CommandExt` est un *trait* : l'importer ajoute à `Command` des méthodes
        // propres à Windows, comme `creation_flags`.
        use std::os::windows::process::CommandExt;
        /// Valeur fixée par l'API Windows (voir « Process Creation Flags »).
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Un dépôt Git ouvert par rewind.
///
/// `Clone` : une copie ne coûte qu'un chemin ; l'application graphique en donne une
/// au fil d'exécution qui relit le dépôt en arrière-plan.
#[derive(Debug, Clone)]
pub struct Repo {
    /// Dossier racine du dépôt (celui qui contient `.git`).
    root: PathBuf,
}

impl Repo {
    /// Trouve le dépôt qui contient `start` (le dossier lui-même ou un parent).
    ///
    /// `&Path` est un *emprunt* : la fonction lit le chemin sans en devenir
    /// propriétaire, l'appelant le garde.
    pub fn discover(start: &Path) -> Result<Self, GitError> {
        let args = ["rev-parse", "--show-toplevel"];
        let mut cmd = hidden_command("git");
        cmd.arg("-C").arg(start).args(args);
        match execute(cmd, &args) {
            Ok(output) => Ok(Repo {
                root: PathBuf::from(output.trim()),
            }),
            // Si Git échoue ici, c'est que le dossier n'est pas un dépôt.
            Err(GitError::CommandFailed { .. }) => {
                Err(GitError::NotARepository(start.to_path_buf()))
            }
            Err(other) => Err(other),
        }
    }

    /// Dossier racine du dépôt.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Nom du dépôt (le nom de son dossier racine).
    pub fn name(&self) -> String {
        self.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.root.display().to_string())
    }

    /// Prépare une commande `git -C <racine> <args...>` sans la lancer.
    /// Utile quand on veut ajouter des variables d'environnement avant.
    pub(crate) fn command(&self, args: &[&str]) -> Command {
        let mut cmd = hidden_command("git");
        cmd.arg("-C")
            .arg(&self.root)
            .args(args)
            // Empêche `git status` de poser des verrous : rewind rafraîchit souvent,
            // il ne doit pas gêner une commande Git lancée en parallèle.
            .env("GIT_OPTIONAL_LOCKS", "0");
        cmd
    }

    /// Lance une commande Git dans ce dépôt et renvoie ce qu'elle affiche.
    pub fn run(&self, args: &[&str]) -> Result<String, GitError> {
        execute(self.command(args), args)
    }

    /// Chemin absolu d'un fichier interne de Git (dans le dossier `.git`).
    pub(crate) fn git_path(&self, name: &str) -> Result<PathBuf, GitError> {
        let output = self.run(&["rev-parse", "--path-format=absolute", "--git-path", name])?;
        Ok(PathBuf::from(output.trim()))
    }

    /// Lit l'état actuel du dépôt : branche, fichiers modifiés, etc.
    pub fn status(&self) -> Result<RepoStatus, GitError> {
        // `--porcelain=v2` : format stable prévu pour les programmes.
        // `-z` : séparateur `\0`, pour gérer les noms de fichiers avec espaces ou accents.
        let output = self.run(&["status", "--porcelain=v2", "--branch", "-z"])?;
        // Le `?` ci-dessus : en cas d'erreur, on la renvoie immédiatement à l'appelant.
        RepoStatus::parse(&output)
    }
}

/// Lance une commande Git déjà préparée et récupère sa sortie standard.
/// `args` sert uniquement à écrire un message d'erreur lisible.
pub(crate) fn execute(mut cmd: Command, args: &[&str]) -> Result<String, GitError> {
    let describe = || format!("git {}", args.join(" "));
    let output = cmd.output().map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            GitError::GitNotFound
        } else {
            GitError::CommandFailed {
                command: describe(),
                stderr: e.to_string(),
            }
        }
    })?;

    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: describe(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
