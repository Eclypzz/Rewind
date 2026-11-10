//! Journal des actions faites avec rewind.
//!
//! Stocké dans `.git/rewind/journal` (donc jamais commité), une ligne par action :
//! `<horodatage>\t<référence du snapshot>\t<description>`

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::git::{GitError, Repo};
use crate::snapshot::Snapshot;

/// Une action enregistrée dans le journal.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalEntry {
    /// Date de l'action, en secondes depuis le 1er janvier 1970 (format Unix).
    pub timestamp: u64,
    /// Snapshot pris juste AVANT l'action : y revenir annule l'action.
    pub snapshot: String,
    /// Description lisible, par exemple « Indexer src/main.rs ».
    pub description: String,
}

impl Repo {
    /// Toutes les actions enregistrées, de la plus ancienne à la plus récente.
    pub fn journal(&self) -> Result<Vec<JournalEntry>, GitError> {
        let path = self.git_path("rewind/journal")?;
        if !path.exists() {
            return Ok(Vec::new());
        }
        let content = fs::read_to_string(path)?;
        // `filter_map` ignore les lignes abîmées au lieu de tout faire échouer.
        Ok(content.lines().filter_map(parse_line).collect())
    }

    /// La dernière action enregistrée, s'il y en a une.
    pub fn last_action(&self) -> Result<Option<JournalEntry>, GitError> {
        Ok(self.journal()?.pop())
    }

    /// Ajoute une action à la fin du journal.
    pub(crate) fn record(&self, snapshot: &Snapshot, description: &str) -> Result<(), GitError> {
        let path = self.git_path("rewind/journal")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        // Une description ne doit pas casser le format : pas de tabulation ni de retour à la ligne.
        let description = description.replace(['\t', '\n', '\r'], " ");

        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{timestamp}\t{}\t{description}", snapshot.reference)?;
        Ok(())
    }
}

fn parse_line(line: &str) -> Option<JournalEntry> {
    let mut parts = line.splitn(3, '\t');
    Some(JournalEntry {
        timestamp: parts.next()?.parse().ok()?,
        snapshot: parts.next()?.to_string(),
        description: parts.next()?.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_une_ligne_valide() {
        let entry = parse_line("1700000000\trefs/rewind/snapshots/1\tIndexer a.txt").unwrap();
        assert_eq!(entry.timestamp, 1_700_000_000);
        assert_eq!(entry.snapshot, "refs/rewind/snapshots/1");
        assert_eq!(entry.description, "Indexer a.txt");
    }

    #[test]
    fn ignore_une_ligne_abimee() {
        assert!(parse_line("pas un nombre\tref\tdesc").is_none());
        assert!(parse_line("123").is_none());
    }
}
