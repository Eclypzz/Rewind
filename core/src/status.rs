//! Lecture de `git status --porcelain=v2 --branch -z`.
//!
//! Exemple de sortie (les `\0` séparent les entrées) :
//! ```text
//! # branch.oid 1a2b3c...
//! # branch.head main
//! # branch.upstream origin/main
//! # branch.ab +1 -0
//! 1 .M N... 100644 100644 100644 <hash> <hash> src/main.rs
//! ? notes.txt
//! ```

use crate::git::GitError;

/// Informations sur la branche actuelle.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BranchInfo {
    /// Nom de la branche (vide si HEAD est détachée).
    pub head: String,
    /// Vrai si on n'est sur aucune branche (HEAD détachée).
    pub detached: bool,
    /// Hash du commit actuel, `None` si le dépôt n'a encore aucun commit.
    pub oid: Option<String>,
    /// Branche distante suivie, par exemple `origin/main`.
    pub upstream: Option<String>,
    /// Nombre de commits locaux pas encore envoyés (push).
    pub ahead: u32,
    /// Nombre de commits distants pas encore récupérés (pull).
    pub behind: u32,
}

/// Type de modification d'un fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
}

impl Change {
    /// Convertit la lettre utilisée par Git (`M`, `A`, `D`...). `.` = aucun changement.
    fn from_code(code: char) -> Option<Change> {
        match code {
            '.' => None,
            'A' => Some(Change::Added),
            'D' => Some(Change::Deleted),
            'R' => Some(Change::Renamed),
            'C' => Some(Change::Copied),
            'T' => Some(Change::TypeChanged),
            // `M` et tout code inconnu : on considère le fichier comme modifié.
            _ => Some(Change::Modified),
        }
    }

    /// Libellé en français pour l'interface.
    pub fn label(self) -> &'static str {
        match self {
            Change::Added => "nouveau",
            Change::Modified => "modifié",
            Change::Deleted => "supprimé",
            Change::Renamed => "renommé",
            Change::Copied => "copié",
            Change::TypeChanged => "type changé",
        }
    }

    /// Symbole court pour l'interface.
    pub fn symbol(self) -> char {
        match self {
            Change::Added => '+',
            Change::Modified => '~',
            Change::Deleted => '-',
            Change::Renamed => '→',
            Change::Copied => 'C',
            Change::TypeChanged => 'T',
        }
    }
}

/// Catégorie d'un fichier dans le statut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// Fichier suivi par Git.
    Tracked,
    /// Fichier en conflit (merge ou rebase en cours).
    Conflict,
    /// Fichier que Git ne suit pas encore.
    Untracked,
}

/// Un fichier qui apparaît dans le statut.
#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    pub path: String,
    /// Ancien chemin, uniquement pour un fichier renommé ou copié.
    pub orig_path: Option<String>,
    pub kind: EntryKind,
    /// Changement déjà indexé (prêt à être commité).
    pub index: Option<Change>,
    /// Changement dans le dossier de travail, pas encore indexé.
    pub worktree: Option<Change>,
}

/// L'état complet du dépôt à un instant donné.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RepoStatus {
    pub branch: BranchInfo,
    pub files: Vec<FileEntry>,
}

impl RepoStatus {
    /// Fichiers prêts à être commités.
    ///
    /// `impl Iterator` : on renvoie un itérateur paresseux, sans copier la liste.
    pub fn staged(&self) -> impl Iterator<Item = &FileEntry> {
        self.files.iter().filter(|f| f.index.is_some())
    }

    /// Fichiers modifiés mais pas encore indexés.
    pub fn unstaged(&self) -> impl Iterator<Item = &FileEntry> {
        self.files.iter().filter(|f| f.worktree.is_some())
    }

    /// Fichiers non suivis par Git.
    pub fn untracked(&self) -> impl Iterator<Item = &FileEntry> {
        self.files.iter().filter(|f| f.kind == EntryKind::Untracked)
    }

    /// Fichiers en conflit.
    pub fn conflicts(&self) -> impl Iterator<Item = &FileEntry> {
        self.files.iter().filter(|f| f.kind == EntryKind::Conflict)
    }

    /// Vrai si rien n'a changé depuis le dernier commit.
    pub fn is_clean(&self) -> bool {
        self.files.is_empty()
    }

    /// Analyse la sortie brute de `git status --porcelain=v2 --branch -z`.
    pub fn parse(raw: &str) -> Result<RepoStatus, GitError> {
        let mut status = RepoStatus::default();
        let mut fields = raw.split('\0').filter(|f| !f.is_empty());

        while let Some(field) = fields.next() {
            if let Some(header) = field.strip_prefix("# ") {
                parse_header(header, &mut status.branch)?;
                continue;
            }

            let entry = match field.as_bytes()[0] {
                // Fichier suivi, modifié.
                b'1' => {
                    let parts = split_fields(field, 9)?;
                    tracked_entry(parts[1], parts[8], None)?
                }
                // Fichier renommé ou copié : l'ancien chemin est dans le champ suivant.
                b'2' => {
                    let parts = split_fields(field, 10)?;
                    let orig = fields
                        .next()
                        .ok_or_else(|| GitError::Parse("ancien chemin manquant".into()))?;
                    tracked_entry(parts[1], parts[9], Some(orig.to_string()))?
                }
                // Conflit.
                b'u' => {
                    let parts = split_fields(field, 11)?;
                    FileEntry {
                        path: parts[10].to_string(),
                        orig_path: None,
                        kind: EntryKind::Conflict,
                        index: None,
                        worktree: None,
                    }
                }
                // Non suivi.
                b'?' => FileEntry {
                    path: field[2..].to_string(),
                    orig_path: None,
                    kind: EntryKind::Untracked,
                    index: None,
                    worktree: None,
                },
                // Fichier ignoré (.gitignore) : on ne l'affiche pas.
                b'!' => continue,
                _ => return Err(GitError::Parse(format!("ligne inconnue : {field}"))),
            };
            status.files.push(entry);
        }

        Ok(status)
    }
}

/// Lit une ligne d'en-tête `branch.xxx`.
fn parse_header(header: &str, branch: &mut BranchInfo) -> Result<(), GitError> {
    let (key, value) = header.split_once(' ').unwrap_or((header, ""));
    match key {
        "branch.oid" => {
            branch.oid = (value != "(initial)").then(|| value.to_string());
        }
        "branch.head" => {
            branch.detached = value == "(detached)";
            branch.head = if branch.detached {
                String::new()
            } else {
                value.to_string()
            };
        }
        "branch.upstream" => branch.upstream = Some(value.to_string()),
        "branch.ab" => {
            // Format : "+<avance> -<retard>"
            let (ahead, behind) = value
                .split_once(' ')
                .ok_or_else(|| GitError::Parse(format!("branch.ab invalide : {value}")))?;
            branch.ahead = parse_count(ahead.trim_start_matches('+'))?;
            branch.behind = parse_count(behind.trim_start_matches('-'))?;
        }
        // Autres en-têtes (stash, etc.) : ignorés pour l'instant.
        _ => {}
    }
    Ok(())
}

fn parse_count(text: &str) -> Result<u32, GitError> {
    text.parse()
        .map_err(|_| GitError::Parse(format!("nombre invalide : {text}")))
}

/// Découpe une ligne en `count` champs séparés par des espaces.
/// Le dernier champ (le chemin) peut lui-même contenir des espaces.
fn split_fields(line: &str, count: usize) -> Result<Vec<&str>, GitError> {
    let parts: Vec<&str> = line.splitn(count, ' ').collect();
    if parts.len() == count {
        Ok(parts)
    } else {
        Err(GitError::Parse(format!("ligne incomplète : {line}")))
    }
}

/// Construit l'entrée d'un fichier suivi à partir de son code `XY`.
/// `X` = état dans l'index, `Y` = état dans le dossier de travail.
fn tracked_entry(xy: &str, path: &str, orig_path: Option<String>) -> Result<FileEntry, GitError> {
    let mut codes = xy.chars();
    let (Some(x), Some(y)) = (codes.next(), codes.next()) else {
        return Err(GitError::Parse(format!("code XY invalide : {xy}")));
    };
    Ok(FileEntry {
        path: path.to_string(),
        orig_path,
        kind: EntryKind::Tracked,
        index: Change::from_code(x),
        worktree: Change::from_code(y),
    })
}

// Tests unitaires : lancés avec `cargo test`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_infos_de_branche() {
        let raw = "# branch.oid abc123\0# branch.head main\0\
                   # branch.upstream origin/main\0# branch.ab +2 -1\0";
        let status = RepoStatus::parse(raw).unwrap();
        assert_eq!(status.branch.head, "main");
        assert_eq!(status.branch.oid.as_deref(), Some("abc123"));
        assert_eq!(status.branch.upstream.as_deref(), Some("origin/main"));
        assert_eq!((status.branch.ahead, status.branch.behind), (2, 1));
        assert!(status.is_clean());
    }

    #[test]
    fn depot_sans_commit_et_head_detachee() {
        let raw = "# branch.oid (initial)\0# branch.head (detached)\0";
        let status = RepoStatus::parse(raw).unwrap();
        assert_eq!(status.branch.oid, None);
        assert!(status.branch.detached);
    }

    #[test]
    fn classe_les_fichiers() {
        let raw = "# branch.head main\0\
            1 M. N... 100644 100644 100644 aaa bbb indexé.rs\0\
            1 .M N... 100644 100644 100644 aaa bbb modifié avec espace.rs\0\
            2 R. N... 100644 100644 100644 aaa bbb R100 nouveau.rs\0ancien.rs\0\
            u UU N... 100644 100644 100644 100644 aaa bbb ccc conflit.rs\0\
            ? brouillon.txt\0";
        let status = RepoStatus::parse(raw).unwrap();

        let staged: Vec<_> = status.staged().map(|f| f.path.as_str()).collect();
        assert_eq!(staged, ["indexé.rs", "nouveau.rs"]);

        let unstaged: Vec<_> = status.unstaged().map(|f| f.path.as_str()).collect();
        assert_eq!(unstaged, ["modifié avec espace.rs"]);

        let renamed = status
            .files
            .iter()
            .find(|f| f.path == "nouveau.rs")
            .unwrap();
        assert_eq!(renamed.orig_path.as_deref(), Some("ancien.rs"));
        assert_eq!(renamed.index, Some(Change::Renamed));

        assert_eq!(status.conflicts().count(), 1);
        assert_eq!(status.untracked().next().unwrap().path, "brouillon.txt");
    }

    #[test]
    fn refuse_une_ligne_inconnue() {
        assert!(RepoStatus::parse("Z bizarre\0").is_err());
    }
}
