//! V2 — Le rebase annulable.
//!
//! Un **rebase** rejoue les commits de la branche actuelle par-dessus une autre
//! branche, comme si on avait commencé son travail à partir de sa dernière version :
//!
//! ```text
//! avant :  main ──●──●──M              après :  main ──●──●──M
//!                  \                                         \
//!          f1       A──B                        f1            A'──B'
//! ```
//!
//! L'historique reste droit (pas de commit de fusion), mais les commits sont
//! **réécrits** (A devient A'). rewind :
//! - montre d'abord les commits rejoués et les conflits probables ;
//! - passe par `perform` : un `u` remet les commits d'origine ;
//! - refuse un rebase qui s'arrêterait sur un conflit (et remet tout en place) :
//!   un rebase en conflit s'arrête commit par commit, ce qui est difficile à
//!   suivre ; une fusion, que rewind sait résoudre, est proposée à la place.

use crate::git::{execute, GitError, Repo};

/// Ce que va faire un rebase, montré avant de confirmer.
#[derive(Debug, Clone, PartialEq)]
pub struct RebasePreview {
    /// Branche actuelle, dont les commits sont rejoués.
    pub branch: String,
    /// Branche par-dessus laquelle on rejoue.
    pub onto: String,
    /// Vrai si la branche part déjà du dernier commit de `onto` : rien à faire.
    pub up_to_date: bool,
    /// Titres des commits rejoués, du plus ancien au plus récent.
    pub commits: Vec<String>,
    /// Fichiers où un conflit est probable (estimation par une fusion simulée).
    pub likely_conflicts: Vec<String>,
    /// Vrai si certains de ces commits ont déjà été envoyés sur le distant :
    /// après le rebase, l'envoi sera refusé (il faudrait forcer).
    pub already_pushed: bool,
}

impl Repo {
    /// Calcule ce que ferait le rebase de la branche actuelle sur `onto`.
    pub fn rebase_preview(&self, onto: &str) -> Result<RebasePreview, GitError> {
        let branch = self.current_branch().ok_or_else(|| {
            GitError::Refused("Tu n'es sur aucune branche (HEAD détachée).".into())
        })?;
        // L'estimation des conflits : la même fusion simulée que pour un merge.
        let simulation = self.preview_between("HEAD", &branch, onto, onto)?;
        let up_to_date = self
            .run(&["merge-base", "--is-ancestor", onto, "HEAD"])
            .is_ok();
        let commits = self
            .run(&[
                "log",
                "--reverse",
                "--format=%s",
                &format!("{onto}..HEAD"),
                "--",
            ])?
            .lines()
            .map(str::to_string)
            .collect();
        // Déjà envoyés : des commits de la branche que le distant connaît déjà.
        let already_pushed = self.has_pushed_commits(onto)?;
        Ok(RebasePreview {
            branch,
            onto: onto.to_string(),
            up_to_date,
            commits,
            likely_conflicts: if up_to_date {
                Vec::new()
            } else {
                simulation.conflicts
            },
            already_pushed,
        })
    }

    /// Rejoue les commits de la branche actuelle par-dessus `onto`. Annulable.
    pub fn rebase(&self, onto: &str) -> Result<String, GitError> {
        let preview = self.rebase_preview(onto)?;
        if preview.up_to_date {
            return Ok(format!(
                "{} part déjà du dernier commit de {onto}",
                preview.branch
            ));
        }
        let status = self.status()?;
        if status.staged().count() + status.unstaged().count() + status.conflicts().count() > 0 {
            return Err(GitError::Refused(
                "Tu as des modifications non commitées : fais un commit (ou annule-les) \
                 avant de rebaser."
                    .into(),
            ));
        }

        self.perform(format!("Rebaser {} sur {onto}", preview.branch), |repo| {
            let args = ["rebase", "-q", onto];
            let mut cmd = repo.command(&args);
            cmd.env("LC_ALL", "C");
            if execute(cmd, &args).is_err() {
                // Jamais de rebase à moitié fait : on remet tout comme avant.
                let _ = repo.run(&["rebase", "--abort"]);
                let files = if preview.likely_conflicts.is_empty() {
                    String::new()
                } else {
                    format!(" (dans {})", preview.likely_conflicts.join(", "))
                };
                return Err(GitError::Refused(format!(
                    "Le rebase s'arrêterait sur un conflit{files} : rien n'a été touché. \
                     Fais plutôt une fusion, dont rewind sait résoudre les conflits."
                )));
            }
            Ok(())
        })
    }

    /// Vrai si un commit de `onto..HEAD` est déjà sur une branche distante.
    fn has_pushed_commits(&self, onto: &str) -> Result<bool, GitError> {
        let mine: Vec<String> = self
            .run(&["rev-list", &format!("{onto}..HEAD"), "--"])?
            .lines()
            .map(str::to_string)
            .collect();
        if mine.is_empty() {
            return Ok(false);
        }
        let not_pushed: Vec<String> = self
            .run(&[
                "rev-list",
                &format!("{onto}..HEAD"),
                "--not",
                "--remotes",
                "--",
            ])?
            .lines()
            .map(str::to_string)
            .collect();
        Ok(not_pushed.len() < mine.len())
    }
}
