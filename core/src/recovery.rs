//! Récupération : retrouver ce qu'une commande tapée HORS de rewind a fait perdre.
//!
//! Git tient un journal local de chaque déplacement de HEAD : le **reflog**.
//! Même après un `git reset --hard`, les commits « effacés » y figurent encore
//! (Git les garde au moins 30 jours). rewind le traduit en français et signale
//! les commits qu'aucune branche ne contient plus : les commits **perdus**.

use std::collections::HashSet;

use crate::git::{GitError, Repo};
use crate::snapshot::RestorePreview;

/// Une entrée de l'historique Git (reflog de HEAD).
#[derive(Debug, Clone, PartialEq)]
pub struct GitHistoryEntry {
    /// Commit sur lequel HEAD se trouvait après cette opération.
    pub commit: String,
    pub short: String,
    /// Date de l'opération (secondes Unix).
    pub timestamp: u64,
    /// Ce qui s'est passé, en français.
    pub description: String,
    /// Vrai si plus aucune branche ne contient ce commit.
    pub lost: bool,
}

impl Repo {
    /// Les `limit` derniers déplacements de HEAD, du plus récent au plus ancien.
    pub fn git_history(&self, limit: usize) -> Result<Vec<GitHistoryEntry>, GitError> {
        // `log -g` parcourt le reflog ; `%gd` donne « HEAD@{date} », `%gs` la raison.
        let output = match self.run(&[
            "log",
            "-g",
            "--date=unix",
            &format!("-n{limit}"),
            "--format=%H%x00%h%x00%gd%x00%gs",
            "HEAD",
            "--",
        ]) {
            Ok(output) => output,
            // Dépôt sans aucun commit : pas encore de reflog.
            Err(_) => return Ok(Vec::new()),
        };

        let mut entries: Vec<GitHistoryEntry> =
            output.lines().filter_map(parse_reflog_line).collect();

        let commits: Vec<&str> = entries.iter().map(|e| e.commit.as_str()).collect();
        let lost = self.unreachable_from_branches(&commits);
        for entry in &mut entries {
            entry.lost = lost.contains(&entry.commit);
        }
        Ok(entries)
    }

    /// Ce que changerait le retour de la branche actuelle sur ce commit.
    pub fn preview_reset(&self, commit: &str) -> Result<RestorePreview, GitError> {
        self.preview_restore(&self.commit_as_snapshot(commit)?)
    }

    /// Ramène la branche actuelle sur un commit, fichiers compris. Annulable.
    pub fn reset_to_commit(&self, commit: &str) -> Result<String, GitError> {
        let branch = self.current_branch().ok_or_else(|| {
            GitError::Refused("Tu n'es sur aucune branche (HEAD détachée).".into())
        })?;
        let target = self.commit_as_snapshot(commit)?;
        // Revenir sur un commit plus ancien retirerait des commits déjà envoyés ?
        // Même protection que pour l'annulation (voir `actions.rs`).
        let pushed = self.pushed_commits_removed_by(&target)?;
        if !pushed.is_empty() {
            return Err(GitError::AlreadyPushed(pushed));
        }
        let label = self
            .run(&["log", "-1", "--format=%h « %s »", commit, "--"])?
            .trim()
            .to_string();
        self.perform(format!("Ramener {branch} sur {label}"), |repo| {
            repo.restore(&target)
        })
    }

    /// Parmi ces commits, ceux qu'aucune branche locale ne contient.
    /// Un seul appel à Git : « ce qui est accessible depuis ces commits, sauf
    /// depuis les branches ».
    fn unreachable_from_branches(&self, commits: &[&str]) -> HashSet<String> {
        if commits.is_empty() {
            return HashSet::new();
        }
        let mut args = vec!["rev-list"];
        args.extend(commits);
        args.extend(["--not", "--branches", "--"]);
        self.run(&args)
            .map(|output| output.lines().map(str::to_string).collect())
            // Si Git échoue (commit déjà nettoyé, par exemple), on ne signale rien.
            .unwrap_or_default()
    }
}

fn parse_reflog_line(line: &str) -> Option<GitHistoryEntry> {
    let mut fields = line.split('\0');
    let commit = fields.next()?.to_string();
    let short = fields.next()?.to_string();
    // « HEAD@{1731234567} » → 1731234567
    let timestamp = fields
        .next()?
        .split_once('{')
        .and_then(|(_, rest)| rest.strip_suffix('}'))
        .and_then(|n| n.parse().ok())
        .unwrap_or_default();
    let description = translate(fields.next().unwrap_or_default());
    Some(GitHistoryEntry {
        commit,
        short,
        timestamp,
        description,
        lost: false,
    })
}

/// Traduit la raison notée par Git (`commit: …`, `reset: moving to …`…).
fn translate(reason: &str) -> String {
    let (action, detail) = reason.split_once(": ").unwrap_or((reason, ""));
    match action {
        "commit" => format!("Commit « {detail} »"),
        "commit (initial)" => format!("Premier commit « {detail} »"),
        "commit (amend)" => format!("Commit modifié « {detail} »"),
        "commit (merge)" => format!("Commit de fusion « {detail} »"),
        "reset" => format!("Reset vers {}", detail.trim_start_matches("moving to ")),
        "checkout" => match detail
            .strip_prefix("moving from ")
            .and_then(|d| d.split_once(" to "))
        {
            Some((from, to)) => format!("Passage de {from} à {to}"),
            None => format!("Changement de branche ({detail})"),
        },
        "cherry-pick" => format!("Cherry-pick « {detail} »"),
        "pull" => "Pull".to_string(),
        "rewind" => format!("rewind : {detail}"),
        "" => "Déplacement de HEAD".to_string(),
        _ if action.starts_with("merge ") => format!("Fusion de {}", &action[6..]),
        _ if action.starts_with("rebase") => "Rebase".to_string(),
        _ => reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traduit_les_raisons_de_git() {
        assert_eq!(translate("commit: Ajout"), "Commit « Ajout »");
        assert_eq!(translate("reset: moving to HEAD~2"), "Reset vers HEAD~2");
        assert_eq!(
            translate("checkout: moving from main to f1"),
            "Passage de main à f1"
        );
        assert_eq!(translate("merge f1: Fast-forward"), "Fusion de f1");
        assert_eq!(
            translate("rewind: retour en arrière"),
            "rewind : retour en arrière"
        );
        assert_eq!(translate("rebase (finish): returning"), "Rebase");
        assert_eq!(
            translate("quelque chose d'inconnu"),
            "quelque chose d'inconnu"
        );
    }

    #[test]
    fn lit_une_ligne_du_reflog() {
        let entry = parse_reflog_line("abc123\0abc\0HEAD@{1731234567}\0commit: Ajout").unwrap();
        assert_eq!(entry.timestamp, 1_731_234_567);
        assert_eq!(entry.description, "Commit « Ajout »");
    }
}
