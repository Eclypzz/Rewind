//! Les dépôts ouverts récemment, proposés à l'ouverture de rewind.
//!
//! Ils sont rangés dans un petit fichier texte (un chemin par ligne) dans le
//! dossier de configuration de l'utilisateur, pas dans un dépôt : ils concernent
//! rewind lui-même. Le dossier est passé en paramètre, pour pouvoir tester.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::git::GitError;

/// Nombre maximum de dépôts retenus.
pub const MAX_RECENTS: usize = 10;

pub struct RecentRepos {
    file: PathBuf,
    paths: Vec<PathBuf>,
}

impl RecentRepos {
    /// Le dossier de configuration de rewind : `%APPDATA%\rewind` sous Windows,
    /// `$XDG_CONFIG_HOME/rewind` ou `~/.config/rewind` ailleurs.
    pub fn default_dir() -> Option<PathBuf> {
        let base = if cfg!(windows) {
            env::var_os("APPDATA").map(PathBuf::from)
        } else {
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        };
        base.map(|base| base.join("rewind"))
    }

    /// Lit la liste ; un fichier absent ou illisible donne simplement une liste vide.
    pub fn load(config_dir: &Path) -> Self {
        let file = config_dir.join("recents");
        let paths = fs::read_to_string(&file)
            .map(|content| content.lines().map(PathBuf::from).collect())
            .unwrap_or_default();
        RecentRepos { file, paths }
    }

    /// Les dépôts récents qui existent encore, le plus récent en premier.
    pub fn list(&self) -> Vec<PathBuf> {
        self.paths.iter().filter(|p| p.is_dir()).cloned().collect()
    }

    /// Retient un dépôt : il passe en tête de liste, sans doublon.
    pub fn remember(&mut self, path: &Path) -> Result<(), GitError> {
        // Chemin complet, pour reconnaître le même dépôt donné de deux façons
        // (`absolute` plutôt que `canonicalize`, qui ajoute « \\?\ » sous Windows).
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.paths.retain(|p| p != &path && p.is_dir());
        self.paths.insert(0, path);
        self.paths.truncate(MAX_RECENTS);

        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir)?;
        }
        let content: Vec<String> = self.paths.iter().map(|p| p.display().to_string()).collect();
        fs::write(&self.file, content.join("\n"))?;
        Ok(())
    }
}
