//! Défaire un commit déjà envoyé.
//!
//! Un commit envoyé sur le dépôt distant ne s'annule pas en le retirant de la
//! branche : il resterait là-bas, la branche locale serait « en retard », et le
//! prochain commit la ferait diverger (envoi refusé). On le défait donc par un
//! **nouveau commit inverse** (`git revert`) : l'historique est gardé, et il suffit
//! d'envoyer ce nouveau commit.
//!
//! ```text
//! avant :   A ── B (envoyé)
//! après :   A ── B ── B⁻¹    (B⁻¹ défait B ; tout le monde le reçoit au prochain pull)
//! ```
//!
//! C'est une action rewind comme une autre : snapshot avant, annulable avec `u`.

use crate::git::{GitError, Repo};

/// Ce que ferait un revert, montré avant de confirmer.
#[derive(Debug, Clone, PartialEq)]
pub struct RevertPreview {
    /// Les commits défaits : (identifiant court, titre), du plus récent au plus ancien.
    pub commits: Vec<(String, String)>,
    /// Les fichiers touchés.
    pub files: Vec<String>,
}

impl Repo {
    /// Ce que ferait le revert de ces commits, sans rien toucher.
    pub fn preview_revert(&self, commits: &[String]) -> Result<RevertPreview, GitError> {
        let mut described = Vec::new();
        let mut files: Vec<String> = Vec::new();
        for commit in commits {
            let line = self.run(&["log", "-1", "--format=%h%x00%s", commit, "--"])?;
            let (short, subject) = line.trim().split_once('\0').unwrap_or((line.trim(), ""));
            described.push((short.to_string(), subject.to_string()));
            // `-m --first-parent` : pour un commit de fusion, les fichiers changés
            // par rapport à son premier parent (ceux que le revert défera).
            let names = self.run(&[
                "diff-tree",
                "--no-commit-id",
                "--name-only",
                "-r",
                "-m",
                "--first-parent",
                commit,
            ])?;
            for name in names.lines().filter(|l| !l.is_empty()) {
                if !files.iter().any(|f| f == name) {
                    files.push(name.to_string());
                }
            }
        }
        Ok(RevertPreview {
            commits: described,
            files,
        })
    }

    /// Défait ces commits par de nouveaux commits inverses, du plus récent au plus
    /// ancien. Refusé (sans rien toucher) s'il reste des modifications non commitées,
    /// ou si un revert bute sur un conflit.
    pub fn revert_commits(&self, commits: &[String]) -> Result<String, GitError> {
        if commits.is_empty() {
            return Err(GitError::Refused("Aucun commit à défaire.".into()));
        }
        let status = self.status()?;
        if status.staged().count() + status.unstaged().count() + status.conflicts().count() > 0 {
            return Err(GitError::Refused(
                "Tu as des modifications non commitées : fais un commit (ou annule-les) \
                 avant de défaire un commit."
                    .into(),
            ));
        }
        let preview = self.preview_revert(commits)?;
        let description = match preview.commits.as_slice() {
            [(_, subject)] => format!("Défaire « {subject} » par un commit inverse"),
            all => format!("Défaire {} commits par des commits inverses", all.len()),
        };
        let before = self
            .head_commit()
            .ok_or_else(|| GitError::Refused("Le dépôt n'a encore aucun commit.".into()))?;

        self.perform(description, |repo| {
            for commit in commits {
                let mut args = vec!["revert", "--no-edit"];
                // Un commit de fusion a deux parents : `-m 1` défait ce qu'il a
                // apporté par rapport au premier (la branche qui a reçu la fusion).
                if repo.is_merge_commit(commit)? {
                    args.extend(["-m", "1"]);
                }
                args.push(commit);
                if repo.run(&args).is_err() {
                    // Jamais de revert à moitié fait : on remet tout comme avant.
                    let _ = repo.run(&["revert", "--abort"]);
                    repo.run(&["reset", "-q", "--hard", &before])?;
                    return Err(GitError::Refused(
                        "Défaire ce commit bute sur un conflit avec du travail plus récent : \
                         rien n'a été touché. Corrige plutôt à la main, par un nouveau commit."
                            .into(),
                    ));
                }
            }
            Ok(())
        })
    }

    fn is_merge_commit(&self, commit: &str) -> Result<bool, GitError> {
        let parents = self.run(&["rev-list", "--parents", "-n1", commit, "--"])?;
        Ok(parents.split_whitespace().count() > 2)
    }

    /// Parmi les commits que `tip` a et que `target` n'a pas, ceux que la branche
    /// distante suivie (`upstream`) contient déjà, du plus récent au plus ancien.
    pub(crate) fn pushed_between(
        &self,
        target: &str,
        tip: &str,
        upstream: &str,
    ) -> Result<Vec<String>, GitError> {
        let removed = self.run(&["rev-list", tip, &format!("^{target}"), "--"])?;
        // Ceux que la branche distante n'a pas : ils ne sont pas envoyés.
        let local_only = self.run(&[
            "rev-list",
            tip,
            &format!("^{target}"),
            &format!("^{upstream}"),
            "--",
        ])?;
        Ok(removed
            .lines()
            .filter(|c| !local_only.lines().any(|l| l == *c))
            .map(str::to_string)
            .collect())
    }
}
