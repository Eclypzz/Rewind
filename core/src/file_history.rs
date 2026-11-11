//! V2 — L'historique d'un seul fichier.
//!
//! On liste les commits qui ont touché ce fichier (en suivant ses renommages,
//! grâce à `git log --follow`), on montre ce que chacun a changé (un *diff*),
//! et on peut remettre le fichier comme à n'importe quelle version, sans toucher
//! aux autres fichiers. Cette restauration passe par `perform` : annulable.

use std::fs;

use crate::git::{GitError, Repo};

/// Une version d'un fichier : un commit qui l'a modifié.
#[derive(Debug, Clone, PartialEq)]
pub struct FileVersion {
    /// Numéro de la version : 1 pour la plus ancienne.
    pub number: usize,
    pub commit: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    /// Date du commit (secondes Unix).
    pub timestamp: u64,
    /// Chemin du fichier à cette version (il a pu être renommé depuis).
    pub path: String,
}

/// Le type d'une ligne de diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    /// En-tête d'un bloc de changements (`@@ … @@`).
    Hunk,
    Added,
    Removed,
    /// Ligne inchangée, montrée pour le contexte.
    Context,
}

/// Une ligne de diff, sans son préfixe `+`, `-` ou espace.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
}

impl Repo {
    /// Les versions d'un fichier, de la plus ancienne à la plus récente
    /// (seulement les `limit` plus récentes, avec leur vrai numéro).
    pub fn file_history(&self, path: &str, limit: usize) -> Result<Vec<FileVersion>, GitError> {
        // `%x1e` sépare les commits ; `--name-only` ajoute le chemin du fichier
        // à ce commit, ce qui permet de suivre ses renommages.
        let output = match self.run(&[
            "log",
            "--follow",
            "--name-only",
            "--format=%x1e%H%x00%h%x00%ct%x00%an%x00%s",
            "--",
            path,
        ]) {
            Ok(output) => output,
            Err(_) => return Ok(Vec::new()), // Pas encore de commit.
        };

        let mut versions: Vec<FileVersion> = output
            .split('\x1e')
            .filter_map(|record| {
                let mut lines = record.lines().filter(|l| !l.is_empty());
                let mut fields = lines.next()?.split('\0');
                Some(FileVersion {
                    number: 0,
                    commit: fields.next()?.to_string(),
                    short: fields.next()?.to_string(),
                    timestamp: fields.next()?.parse().unwrap_or_default(),
                    author: fields.next()?.to_string(),
                    subject: fields.next().unwrap_or_default().to_string(),
                    path: lines.next().unwrap_or(path).to_string(),
                })
            })
            .collect();

        // `git log` donne les plus récentes d'abord : on remet dans l'ordre et on numérote.
        versions.reverse();
        for (i, version) in versions.iter_mut().enumerate() {
            version.number = i + 1;
        }
        let skip = versions.len().saturating_sub(limit);
        Ok(versions.split_off(skip))
    }

    /// Les fichiers suivis par Git, triés : ceux dont on peut voir les versions.
    pub fn tracked_files(&self) -> Result<Vec<String>, GitError> {
        // `-z` sépare les chemins par un octet nul : aucun nom de fichier ne peut en
        // contenir, contrairement aux espaces ou aux retours à la ligne.
        let output = self.run(&["ls-files", "-z"])?;
        let mut files: Vec<String> = output
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(str::to_string)
            .collect();
        files.sort();
        Ok(files)
    }

    /// Le contenu du fichier à cette version (texte ; un fichier binaire est
    /// rendu au mieux).
    pub fn file_content(&self, version: &FileVersion) -> Result<String, GitError> {
        Ok(String::from_utf8_lossy(&self.blob(version)?).into_owned())
    }

    /// Ce que cette version a changé dans le fichier, par rapport à la précédente.
    pub fn file_diff(&self, version: &FileVersion) -> Result<Vec<DiffLine>, GitError> {
        let output = self.run(&[
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "-M",
            &version.commit,
            "--",
            &version.path,
        ])?;
        Ok(parse_diff(&output))
    }

    /// Les différences entre deux versions quelconques du fichier (de `from` à `to`),
    /// même s'il a été renommé entre les deux.
    pub fn file_diff_between(
        &self,
        from: &FileVersion,
        to: &FileVersion,
    ) -> Result<Vec<DiffLine>, GitError> {
        // `git diff A:chemin B:chemin` compare directement deux contenus.
        let output = self.run(&[
            "diff",
            "--no-color",
            "--no-ext-diff",
            &format!("{}:{}", from.commit, from.path),
            &format!("{}:{}", to.commit, to.path),
        ])?;
        Ok(parse_diff(&output))
    }

    /// Remet le fichier `current_path` comme à cette version. Seul ce fichier
    /// change ; l'index et les autres fichiers ne bougent pas. Annulable.
    pub fn restore_file_version(
        &self,
        current_path: &str,
        version: &FileVersion,
    ) -> Result<String, GitError> {
        let content = self.blob(version)?;
        let description = format!(
            "Remettre {current_path} à la version {} ({} « {} »)",
            version.number, version.short, version.subject
        );
        self.perform(description, |repo| {
            fs::write(repo.root().join(current_path), &content).map_err(GitError::from)
        })
    }

    /// Les octets exacts du fichier à cette version.
    fn blob(&self, version: &FileVersion) -> Result<Vec<u8>, GitError> {
        let spec = format!("{}:{}", version.commit, version.path);
        let output = self
            .command(&["cat-file", "blob", &spec])
            .output()
            .map_err(GitError::from)?;
        if !output.status.success() {
            return Err(GitError::Refused(format!(
                "{} n'existe pas à la version {}.",
                version.path, version.short
            )));
        }
        Ok(output.stdout)
    }
}

/// Lit la sortie de `git show` : on garde les blocs de changements.
fn parse_diff(output: &str) -> Vec<DiffLine> {
    let mut lines = Vec::new();
    let mut in_hunk = false;
    for line in output.lines() {
        if line.starts_with("@@") {
            in_hunk = true;
            lines.push(DiffLine {
                kind: DiffLineKind::Hunk,
                text: line.to_string(),
            });
            continue;
        }
        // Avant le premier bloc : les en-têtes (diff --git, index, ---, +++).
        if !in_hunk {
            continue;
        }
        if line.starts_with("diff --git") {
            in_hunk = false;
            continue;
        }
        let (kind, text) = match line.chars().next() {
            Some('+') => (DiffLineKind::Added, &line[1..]),
            Some('-') => (DiffLineKind::Removed, &line[1..]),
            Some(' ') => (DiffLineKind::Context, &line[1..]),
            _ => continue, // « \ No newline at end of file », etc.
        };
        lines.push(DiffLine {
            kind,
            text: text.to_string(),
        });
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_un_diff() {
        let output = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n\
                      @@ -1 +1 @@\n-ancien\n+nouveau\n contexte\n";
        let diff = parse_diff(output);
        let kinds: Vec<DiffLineKind> = diff.iter().map(|l| l.kind).collect();
        assert_eq!(
            kinds,
            [
                DiffLineKind::Hunk,
                DiffLineKind::Removed,
                DiffLineKind::Added,
                DiffLineKind::Context
            ]
        );
        assert_eq!(diff[1].text, "ancien");
    }
}
