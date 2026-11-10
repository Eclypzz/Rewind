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
            GitError::Parse(detail) => {
                write!(f, "Réponse de Git inattendue : {detail}")
            }
        }
    }
}

impl std::error::Error for GitError {}

/// Un dépôt Git ouvert par rewind.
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
        match run_git(start, &["rev-parse", "--show-toplevel"]) {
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

    /// Lance une commande Git dans ce dépôt et renvoie ce qu'elle affiche.
    pub fn run(&self, args: &[&str]) -> Result<String, GitError> {
        run_git(&self.root, args)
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

/// Exécute `git -C <dossier> <args...>` et récupère la sortie standard.
fn run_git(dir: &Path, args: &[&str]) -> Result<String, GitError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        // Empêche `git status` de poser des verrous : rewind rafraîchit souvent,
        // il ne doit pas gêner une commande Git lancée en parallèle.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                GitError::GitNotFound
            } else {
                GitError::CommandFailed {
                    command: format!("git {}", args.join(" ")),
                    stderr: e.to_string(),
                }
            }
        })?;

    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
