//! Échanges avec le dépôt distant (GitHub, GitLab…) : fetch, pull, push.
//!
//! - **fetch** met à jour ce que rewind sait du distant, sans toucher à tes branches.
//! - **pull** avance ta branche jusqu'au distant. Il passe par `perform` : annulable.
//!   Si les deux côtés ont avancé, il fusionne le distant dans la branche (voir
//!   `merge.rs`) ; s'il y a des conflits, la fusion reste en cours pour les
//!   résoudre (voir `conflicts.rs`).
//! - **push** envoie tes commits. Il ne peut pas être annulé (d'autres personnes
//!   ont peut-être déjà récupéré ces commits) : il n'entre pas dans le journal,
//!   et l'interface montre un aperçu avant de confirmer.

use crate::git::{execute, GitError, Repo};

/// Début de la description d'un pull dans le journal : « Récupérer origin/main dans main ».
pub(crate) const PULL_PREFIX: &str = "Récupérer ";

/// Ce qu'un push va envoyer, montré avant de confirmer.
#[derive(Debug, Clone, PartialEq)]
pub struct PushPreview {
    /// Branche locale envoyée.
    pub branch: String,
    /// Destination, par exemple `origin/main`.
    pub target: String,
    /// Vrai si la branche n'existe pas encore sur le distant :
    /// le push la créera et la reliera à la branche locale.
    pub sets_upstream: bool,
    /// Titres des commits envoyés, du plus ancien au plus récent.
    pub commits: Vec<String>,
}

/// Où envoyer une branche.
struct PushTarget {
    remote: String,
    /// Nom de la branche sur le distant.
    remote_branch: String,
    sets_upstream: bool,
}

impl Repo {
    /// Met à jour ce que rewind sait du distant, sans toucher aux branches locales.
    pub fn fetch(&self) -> Result<String, GitError> {
        self.default_remote()?;
        self.network(&["fetch", "--prune", "--all"])?;
        Ok("Distant actualisé".to_string())
    }

    /// Récupère les nouveaux commits du distant dans la branche actuelle.
    pub fn pull(&self) -> Result<String, GitError> {
        let branch = self.require_branch()?;
        let upstream = self.upstream_of(&branch).ok_or_else(|| {
            GitError::Refused(format!(
                "La branche {branch} n'est pas encore sur le distant : envoie-la d'abord."
            ))
        })?;
        self.fetch()?;

        let behind = self.count(&format!("HEAD..{upstream}"))?;
        let ahead = self.count(&format!("{upstream}..HEAD"))?;
        if behind == 0 {
            return Ok(format!("{branch} est déjà à jour"));
        }
        if ahead > 0 {
            // Les deux côtés ont avancé : on fusionne le distant dans la branche.
            // S'il y a des conflits, la fusion reste en cours pour les résoudre.
            return self.merge_with_conflicts(&upstream);
        }

        self.perform(
            format!("{PULL_PREFIX}{upstream} dans {branch}"),
            |repo| match repo.network(&["merge", "--ff-only", "-q", &upstream]) {
                Err(GitError::CommandFailed { stderr, .. })
                    if stderr.contains("would be overwritten") =>
                {
                    Err(GitError::Refused(
                        "Ton travail en cours serait écrasé par les nouveaux commits. \
                         Fais un commit de tes modifications, ou annule-les, avant de récupérer."
                            .into(),
                    ))
                }
                other => other.map(drop),
            },
        )
    }

    /// Ce que va envoyer un push de la branche actuelle.
    pub fn push_preview(&self) -> Result<PushPreview, GitError> {
        let branch = self.require_branch()?;
        let target = self.push_target(&branch)?;

        // Commits pas encore sur le distant.
        let range = match self.upstream_of(&branch) {
            Some(upstream) if !target.sets_upstream => vec![format!("{upstream}..HEAD")],
            // Nouvelle branche : tout ce qui n'est sur aucune branche distante.
            _ => vec![
                "HEAD".to_string(),
                "--not".to_string(),
                "--remotes".to_string(),
            ],
        };
        let mut args = vec!["log", "--reverse", "--format=%s"];
        args.extend(range.iter().map(String::as_str));
        args.push("--");
        let commits = self.run(&args)?.lines().map(str::to_string).collect();

        Ok(PushPreview {
            target: format!("{}/{}", target.remote, target.remote_branch),
            branch,
            sets_upstream: target.sets_upstream,
            commits,
        })
    }

    /// Envoie la branche actuelle sur le distant. Non annulable.
    pub fn push(&self) -> Result<String, GitError> {
        let branch = self.require_branch()?;
        let target = self.push_target(&branch)?;
        let destination = format!("HEAD:refs/heads/{}", target.remote_branch);

        let mut args = vec!["push"];
        if target.sets_upstream {
            // `-u` relie la branche locale à sa nouvelle copie sur le distant.
            args.push("-u");
        }
        args.extend([target.remote.as_str(), destination.as_str()]);

        match self.network(&args) {
            Ok(_) => Ok(format!(
                "Envoyer {branch} sur {}/{}",
                target.remote, target.remote_branch
            )),
            Err(GitError::CommandFailed { stderr, .. }) if stderr.contains("[rejected]") => {
                Err(GitError::Refused(
                    "Le distant contient des commits que tu n'as pas : récupère-les d'abord."
                        .into(),
                ))
            }
            Err(other) => Err(other),
        }
    }

    /// Lance une commande réseau : jamais de question bloquante dans le terminal
    /// (le HUD l'empêcherait d'apparaître), et messages en anglais pour les reconnaître.
    fn network(&self, args: &[&str]) -> Result<String, GitError> {
        let mut cmd = self.command(args);
        cmd.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
        execute(cmd, args)
    }

    fn require_branch(&self) -> Result<String, GitError> {
        self.current_branch()
            .ok_or_else(|| GitError::Refused("Tu n'es sur aucune branche (HEAD détachée).".into()))
    }

    /// Branche distante suivie, par exemple `origin/main`.
    pub(crate) fn upstream_of(&self, branch: &str) -> Option<String> {
        self.run(&[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            &format!("{branch}@{{upstream}}"),
        ])
        .ok()
        .map(|s| s.trim().to_string())
    }

    /// Le distant à utiliser : `origin` s'il existe, sinon le premier.
    fn default_remote(&self) -> Result<String, GitError> {
        let remotes = self.run(&["remote"])?;
        let remotes: Vec<&str> = remotes.lines().collect();
        remotes
            .iter()
            .find(|r| **r == "origin")
            .or(remotes.first())
            .map(|r| r.to_string())
            .ok_or_else(|| {
                GitError::Refused(
                    "Aucun dépôt distant n'est configuré. Ajoute-en un avec : \
                     git remote add origin <adresse>"
                        .into(),
                )
            })
    }

    /// Où envoyer la branche : sa branche suivie si elle en a une,
    /// sinon une branche du même nom sur le distant par défaut.
    fn push_target(&self, branch: &str) -> Result<PushTarget, GitError> {
        let config = |key: &str| {
            self.run(&["config", "--get", &format!("branch.{branch}.{key}")])
                .ok()
                .map(|s| s.trim().to_string())
        };
        match (config("remote"), config("merge")) {
            (Some(remote), Some(merge)) => Ok(PushTarget {
                remote,
                remote_branch: merge.trim_start_matches("refs/heads/").to_string(),
                sets_upstream: false,
            }),
            _ => Ok(PushTarget {
                remote: self.default_remote()?,
                remote_branch: branch.to_string(),
                sets_upstream: true,
            }),
        }
    }

    fn count(&self, range: &str) -> Result<u32, GitError> {
        self.run(&["rev-list", "--count", range, "--"])?
            .trim()
            .parse()
            .map_err(|_| GitError::Parse(format!("nombre de commits illisible pour {range}")))
    }
}
