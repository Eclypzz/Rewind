//! V2 — Le cycle de vie des branches.
//!
//! Une branche supprimée ne disparaît pas de la carte du projet : rewind garde
//! une **fiche** légère (nom, parent, dernier commit, date, fusionnée ou non),
//! affichée comme un « fantôme » dans l'arbre. On peut la recréer d'un geste,
//! ou la retirer de la carte.
//!
//! Les fiches sont rangées dans `.git/rewind/branches-archive`, une par ligne :
//! `nom \t parent \t commit \t date \t fusionnée (0/1) \t titre du dernier commit`.
//! Les commits eux-mêmes restent gardés par les snapshots (voir `snapshot.rs`).

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::git::{GitError, Repo};

/// La fiche d'une branche supprimée.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchivedBranch {
    pub name: String,
    pub parent: Option<String>,
    /// Son dernier commit (hash complet).
    pub commit: String,
    /// Titre de son dernier commit.
    pub subject: String,
    /// Date de la suppression (secondes Unix).
    pub deleted_at: u64,
    /// Vrai si tout son travail était dans une autre branche : « fusionnée ».
    /// Faux : « abandonnée ».
    pub merged: bool,
}

impl Repo {
    /// Les fiches des branches supprimées qui n'existent plus.
    pub fn archived_branches(&self) -> Result<Vec<ArchivedBranch>, GitError> {
        let live: Vec<String> = self
            .local_branch_refs()?
            .into_iter()
            .filter_map(|(r, _)| r.strip_prefix("refs/heads/").map(str::to_string))
            .collect();
        Ok(self
            .read_archive()?
            .into_iter()
            .filter(|record| !live.contains(&record.name))
            .collect())
    }

    /// Recrée une branche supprimée, sur son dernier commit et sous son parent.
    pub fn restore_archived(&self, name: &str) -> Result<String, GitError> {
        let record = self
            .archived_branches()?
            .into_iter()
            .find(|r| r.name == name)
            .ok_or_else(|| GitError::Refused(format!("Aucune fiche pour la branche {name}.")))?;
        let description = self.create_branch(name, &record.commit)?;
        if let Some(parent) = &record.parent {
            self.run(&["config", &format!("branch.{name}.rewindParent"), parent])?;
        }
        Ok(description)
    }

    /// Retire une branche supprimée de la carte (sa fiche est effacée). Elle est
    /// aussi notée comme « oubliée », pour que la détection ne la fasse pas revenir.
    pub fn forget_archived(&self, name: &str) -> Result<(), GitError> {
        let records: Vec<ArchivedBranch> = self
            .read_archive()?
            .into_iter()
            .filter(|r| r.name != name)
            .collect();
        self.write_archive(&records)?;
        let mut forgotten = self.read_forgotten()?;
        if !forgotten.iter().any(|f| f == name) {
            forgotten.push(name.to_string());
        }
        let path = self.git_path("rewind/branches-forgotten")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, forgotten.join("\n"))?;
        Ok(())
    }

    /// Retrouve les branches supprimées HORS de rewind (par exemple avec
    /// `git branch -D` dans un terminal) et leur crée une fiche.
    ///
    /// L'indice : le reflog de HEAD garde « checkout: moving from f9 to main ».
    /// L'entrée juste avant (plus ancienne) dit où était HEAD, donc f9, à ce moment :
    /// c'est le dernier commit connu de f9.
    pub(crate) fn detect_deleted_branches(&self, now: u64) -> Result<(), GitError> {
        let Ok(reflog) = self.run(&["log", "-g", "--format=%H%x00%gs", "HEAD", "--"]) else {
            return Ok(()); // Pas encore d'historique.
        };
        let entries: Vec<(&str, &str)> = reflog
            .lines()
            .filter_map(|line| line.split_once('\0'))
            .collect();

        let live: Vec<String> = self
            .local_branch_refs()?
            .into_iter()
            .filter_map(|(r, _)| r.strip_prefix("refs/heads/").map(str::to_string))
            .collect();
        let known: Vec<String> = self.read_archive()?.into_iter().map(|r| r.name).collect();
        let forgotten = self.read_forgotten()?;
        let mut seen: Vec<String> = Vec::new();

        for (i, (_, reason)) in entries.iter().enumerate() {
            let Some(name) = reason
                .strip_prefix("checkout: moving from ")
                .and_then(|rest| rest.split_once(" to "))
                .map(|(from, _)| from)
            else {
                continue;
            };
            // On ne garde que la mention la plus récente de chaque branche, et seulement
            // les vraies branches disparues (pas un commit détaché, pas une branche oubliée).
            let is_commit = name.len() >= 7 && name.chars().all(|c| c.is_ascii_hexdigit());
            if is_commit
                || seen.iter().any(|s| s == name)
                || live.iter().any(|l| l == name)
                || known.iter().any(|k| k == name)
                || forgotten.iter().any(|f| f == name)
                || self.run(&["check-ref-format", "--branch", name]).is_err()
            {
                seen.push(name.to_string());
                continue;
            }
            seen.push(name.to_string());
            let Some((commit, _)) = entries.get(i + 1) else {
                continue;
            };
            let subject = self
                .run(&["log", "-1", "--format=%s", commit, "--"])
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let merged = !self
                .run(&[
                    "for-each-ref",
                    "--format=%(refname)",
                    "--contains",
                    commit,
                    "refs/heads",
                ])?
                .trim()
                .is_empty();
            self.archive(ArchivedBranch {
                name: name.to_string(),
                parent: None,
                commit: commit.to_string(),
                subject,
                deleted_at: now,
                merged,
            })?;
        }
        Ok(())
    }

    fn read_forgotten(&self) -> Result<Vec<String>, GitError> {
        let content =
            fs::read_to_string(self.git_path("rewind/branches-forgotten")?).unwrap_or_default();
        Ok(content.lines().map(str::to_string).collect())
    }

    /// Prépare la fiche d'une branche avant de la supprimer.
    pub(crate) fn archive_record(&self, name: &str) -> Result<ArchivedBranch, GitError> {
        let reference = format!("refs/heads/{name}");
        let commit = self.run(&["rev-parse", &reference])?.trim().to_string();
        let subject = self
            .run(&["log", "-1", "--format=%s", &reference, "--"])?
            .trim()
            .to_string();
        let parent = self
            .branches()?
            .into_iter()
            .find(|b| b.name == name)
            .and_then(|b| b.parent);
        // Fusionnée si une autre branche contient déjà son dernier commit.
        let merged = self
            .run(&[
                "for-each-ref",
                "--format=%(refname:short)",
                "--contains",
                &commit,
                "refs/heads",
            ])?
            .lines()
            .any(|other| other != name);
        let deleted_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        Ok(ArchivedBranch {
            name: name.to_string(),
            parent,
            commit,
            subject,
            deleted_at,
            merged,
        })
    }

    /// Range une fiche (en remplaçant une ancienne fiche du même nom). Une branche
    /// supprimée de nouveau n'est plus « oubliée ».
    pub(crate) fn archive(&self, record: ArchivedBranch) -> Result<(), GitError> {
        let forgotten: Vec<String> = self
            .read_forgotten()?
            .into_iter()
            .filter(|f| *f != record.name)
            .collect();
        let path = self.git_path("rewind/branches-forgotten")?;
        if path.exists() {
            fs::write(path, forgotten.join("\n"))?;
        }
        let mut records: Vec<ArchivedBranch> = self
            .read_archive()?
            .into_iter()
            .filter(|r| r.name != record.name)
            .collect();
        records.push(record);
        self.write_archive(&records)
    }

    fn read_archive(&self) -> Result<Vec<ArchivedBranch>, GitError> {
        let path = self.git_path("rewind/branches-archive")?;
        let content = fs::read_to_string(path).unwrap_or_default();
        Ok(content.lines().filter_map(parse_record).collect())
    }

    fn write_archive(&self, records: &[ArchivedBranch]) -> Result<(), GitError> {
        let path = self.git_path("rewind/branches-archive")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let lines: Vec<String> = records
            .iter()
            .map(|r| {
                format!(
                    "{}\t{}\t{}\t{}\t{}\t{}",
                    r.name,
                    r.parent.as_deref().unwrap_or("-"),
                    r.commit,
                    r.deleted_at,
                    u8::from(r.merged),
                    r.subject.replace(['\t', '\n'], " ")
                )
            })
            .collect();
        fs::write(path, lines.join("\n"))?;
        Ok(())
    }
}

fn parse_record(line: &str) -> Option<ArchivedBranch> {
    let mut fields = line.splitn(6, '\t');
    let name = fields.next()?.to_string();
    let parent = fields.next()?;
    Some(ArchivedBranch {
        name,
        parent: (parent != "-").then(|| parent.to_string()),
        commit: fields.next()?.to_string(),
        deleted_at: fields.next()?.parse().ok()?,
        merged: fields.next()? == "1",
        subject: fields.next().unwrap_or_default().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_une_fiche() {
        let record = parse_record("f1\tmain\tabc123\t1700000000\t1\tAjout du panier").unwrap();
        assert_eq!(record.parent.as_deref(), Some("main"));
        assert!(record.merged);
        assert_eq!(record.subject, "Ajout du panier");
        assert_eq!(parse_record("racine\t-\tabc\t1\t0\t").unwrap().parent, None);
    }
}
