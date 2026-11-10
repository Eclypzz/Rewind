//! V2 — Résoudre les conflits d'une fusion.
//!
//! Un **conflit**, c'est quand les deux branches ont modifié les mêmes lignes :
//! Git ne peut pas choisir à ta place. Il écrit alors les deux versions dans le
//! fichier, entre des marqueurs :
//!
//! ```text
//! <<<<<<< HEAD
//! ta version (la branche actuelle)
//! =======
//! leur version (la branche fusionnée)
//! >>>>>>> f1
//! ```
//!
//! rewind lit ces marqueurs pour expliquer chaque conflit, puis propose, fichier
//! par fichier : garder ta version, garder la leur, ou corriger soi-même dans son
//! éditeur. On peut à tout moment abandonner la fusion (retour exact à l'état
//! d'avant) ; une fois terminée, `u` l'annule d'un coup, car elle a été lancée
//! par `perform`, qui a pris un snapshot juste avant.
//!
//! Pendant la fusion, les autres actions de rewind sont bloquées
//! (`ensure_no_operation_in_progress` voit le fichier `MERGE_HEAD` de Git).

use std::fs;

use crate::git::{execute, GitError, Repo};
use crate::merge::MergeKind;

/// Quel côté garder pour un fichier en conflit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Ta version : celle de la branche actuelle.
    Ours,
    /// Leur version : celle de la branche fusionnée.
    Theirs,
}

/// Un endroit en conflit dans un fichier : les deux versions des mêmes lignes.
#[derive(Debug, Clone, PartialEq)]
pub struct ConflictHunk {
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
}

/// Un fichier encore en conflit.
#[derive(Debug, Clone, PartialEq)]
pub struct ConflictFile {
    pub path: String,
    /// Les conflits trouvés dans le fichier. Vide si le fichier a été supprimé
    /// d'un côté et modifié de l'autre (pas de lignes à comparer).
    pub hunks: Vec<ConflictHunk>,
}

/// Une fusion en cours, avec ce qui reste à résoudre.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeState {
    /// Branche fusionnée.
    pub source: String,
    /// Branche qui reçoit la fusion.
    pub target: String,
    /// Fichiers encore en conflit.
    pub conflicts: Vec<ConflictFile>,
    /// Fichiers déjà résolus pendant cette fusion.
    pub resolved: Vec<String>,
}

impl Repo {
    /// Fusionne `source`, même s'il y a des conflits : la fusion reste alors en
    /// cours, pour les résoudre. Sans conflit, c'est une fusion normale.
    pub fn merge_with_conflicts(&self, source: &str) -> Result<String, GitError> {
        let preview = self.merge_preview(source)?;
        if preview.kind == MergeKind::UpToDate || preview.conflicts.is_empty() {
            return self.merge(source);
        }
        let status = self.status()?;
        if status.staged().count() + status.unstaged().count() + status.conflicts().count() > 0 {
            return Err(GitError::Refused(
                "Tu as des modifications non commitées : fais un commit (ou annule-les) \
                 avant de fusionner."
                    .into(),
            ));
        }

        let message = format!("Fusionner {source} dans {}", preview.target);
        self.perform(format!("{message} (avec conflits)"), |repo| {
            let mut args = vec!["merge", "-q", "--no-edit", "-m", &message];
            if preview.whitespace_resolved {
                args.extend(["-X", "ignore-space-change"]);
            }
            args.push(source);
            let mut cmd = repo.command(&args);
            cmd.env("LC_ALL", "C");
            if let Err(error) = execute(cmd, &args) {
                // Git échoue aussi quand il s'arrête sur des conflits : c'est le cas
                // attendu si la fusion est restée en cours (fichier MERGE_HEAD).
                // On se fie à cet état plutôt qu'au texte des messages.
                if !repo.git_path("MERGE_HEAD")?.exists() {
                    return Err(error);
                }
            }
            repo.save_merge_info(source, &preview.target, &[])
        })
    }

    /// La fusion en cours, s'il y en a une.
    pub fn merge_state(&self) -> Result<Option<MergeState>, GitError> {
        if !self.git_path("MERGE_HEAD")?.exists() {
            return Ok(None);
        }
        let (source, target, resolved) = self.load_merge_info()?;
        let mut conflicts = Vec::new();
        for entry in self.status()?.conflicts() {
            let content = fs::read_to_string(self.root().join(&entry.path)).unwrap_or_default();
            conflicts.push(ConflictFile {
                path: entry.path.clone(),
                hunks: parse_hunks(&content),
            });
        }
        Ok(Some(MergeState {
            source,
            target,
            conflicts,
            resolved,
        }))
    }

    /// Résout un fichier en gardant un côté entier.
    pub fn resolve_conflict(&self, path: &str, side: Side) -> Result<(), GitError> {
        let state = self.require_conflict(path)?;
        let flag = match side {
            Side::Ours => "--ours",
            Side::Theirs => "--theirs",
        };
        if self.run(&["checkout", flag, "--", path]).is_err() {
            // Ce côté avait supprimé le fichier : le garder, c'est le supprimer.
            self.run(&["rm", "-q", "--", path])?;
        } else {
            self.run(&["add", "--", path])?;
        }
        self.add_resolved(&state, path)
    }

    /// Marque comme résolu un fichier corrigé à la main dans son éditeur.
    pub fn mark_resolved(&self, path: &str) -> Result<(), GitError> {
        let state = self.require_conflict(path)?;
        let file = self.root().join(path);
        if file.exists() {
            let content = fs::read_to_string(&file)?;
            if content
                .lines()
                .any(|l| l.starts_with("<<<<<<<") || l.starts_with(">>>>>>>"))
            {
                return Err(GitError::Refused(format!(
                    "Il reste des marqueurs de conflit (<<<<<<<) dans {path} : \
                     termine la correction, puis réessaie."
                )));
            }
            self.run(&["add", "--", path])?;
        } else {
            self.run(&["rm", "-q", "--", path])?;
        }
        self.add_resolved(&state, path)
    }

    /// Termine la fusion une fois tous les conflits résolus : crée le commit de fusion.
    pub fn merge_continue(&self) -> Result<String, GitError> {
        let state = self
            .merge_state()?
            .ok_or_else(|| GitError::Refused("Aucune fusion en cours.".into()))?;
        if !state.conflicts.is_empty() {
            let paths: Vec<&str> = state.conflicts.iter().map(|c| c.path.as_str()).collect();
            return Err(GitError::Refused(format!(
                "Il reste {} conflit(s) à résoudre : {}.",
                paths.len(),
                paths.join(", ")
            )));
        }
        let message = format!("Fusionner {} dans {}", state.source, state.target);
        self.run(&["commit", "-q", "-m", &message])?;
        self.clear_merge_info();
        Ok(format!(
            "Terminer la fusion de {} dans {}",
            state.source, state.target
        ))
    }

    /// Abandonne la fusion : tout revient exactement comme avant de la lancer.
    pub fn merge_abort(&self) -> Result<(), GitError> {
        if self.git_path("MERGE_HEAD")?.exists() {
            self.run(&["merge", "--abort"])?;
        }
        self.clear_merge_info();
        Ok(())
    }

    fn require_conflict(&self, path: &str) -> Result<MergeState, GitError> {
        let state = self
            .merge_state()?
            .ok_or_else(|| GitError::Refused("Aucune fusion en cours.".into()))?;
        if !state.conflicts.iter().any(|c| c.path == path) {
            return Err(GitError::Refused(format!("{path} n'est pas en conflit.")));
        }
        Ok(state)
    }

    fn add_resolved(&self, state: &MergeState, path: &str) -> Result<(), GitError> {
        let mut resolved = state.resolved.clone();
        resolved.push(path.to_string());
        self.save_merge_info(&state.source, &state.target, &resolved)
    }

    /// Ce que rewind retient de la fusion en cours (`.git/rewind/merge`).
    pub(crate) fn save_merge_info(
        &self,
        source: &str,
        target: &str,
        resolved: &[String],
    ) -> Result<(), GitError> {
        let path = self.git_path("rewind/merge")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut content = format!("source: {source}\ntarget: {target}\n");
        for file in resolved {
            content.push_str(&format!("resolved: {file}\n"));
        }
        fs::write(path, content)?;
        Ok(())
    }

    /// (source, cible, fichiers résolus). Si la fusion a été lancée hors de rewind,
    /// on les retrouve au mieux.
    fn load_merge_info(&self) -> Result<(String, String, Vec<String>), GitError> {
        let content = fs::read_to_string(self.git_path("rewind/merge")?).unwrap_or_default();
        let field = |key: &str| {
            content
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .map(str::to_string)
        };
        let source = field("source: ").unwrap_or_else(|| {
            self.run(&["rev-parse", "--short", "MERGE_HEAD"])
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| "?".into())
        });
        let target = field("target: ")
            .or_else(|| self.current_branch())
            .unwrap_or_else(|| "HEAD".into());
        let resolved = content
            .lines()
            .filter_map(|line| line.strip_prefix("resolved: "))
            .map(str::to_string)
            .collect();
        Ok((source, target, resolved))
    }

    fn clear_merge_info(&self) {
        if let Ok(path) = self.git_path("rewind/merge") {
            let _ = fs::remove_file(path);
        }
    }
}

/// Lit les marqueurs de conflit d'un fichier.
fn parse_hunks(content: &str) -> Vec<ConflictHunk> {
    // Où en est-on dans le fichier : hors conflit, dans « ma version »,
    // dans la version d'origine (style diff3, ignorée), ou dans « leur version ».
    enum Part {
        Outside,
        Ours,
        Base,
        Theirs,
    }
    let mut hunks = Vec::new();
    let mut part = Part::Outside;
    let mut current = ConflictHunk {
        ours: Vec::new(),
        theirs: Vec::new(),
    };
    for line in content.lines() {
        if line.starts_with("<<<<<<<") {
            part = Part::Ours;
        } else if line.starts_with("|||||||") {
            part = Part::Base;
        } else if line.starts_with("=======") && !matches!(part, Part::Outside) {
            part = Part::Theirs;
        } else if line.starts_with(">>>>>>>") {
            hunks.push(std::mem::replace(
                &mut current,
                ConflictHunk {
                    ours: Vec::new(),
                    theirs: Vec::new(),
                },
            ));
            part = Part::Outside;
        } else {
            match part {
                Part::Ours => current.ours.push(line.to_string()),
                Part::Theirs => current.theirs.push(line.to_string()),
                Part::Outside | Part::Base => {}
            }
        }
    }
    hunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_marqueurs_de_conflit() {
        let content = "avant\n<<<<<<< HEAD\nà moi\n=======\nà eux\nà eux 2\n>>>>>>> f1\naprès\n";
        let hunks = parse_hunks(content);
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].ours, ["à moi"]);
        assert_eq!(hunks[0].theirs, ["à eux", "à eux 2"]);
    }

    #[test]
    fn ignore_la_version_d_origine_du_style_diff3() {
        let content = "<<<<<<< HEAD\nà moi\n||||||| base\norigine\n=======\nà eux\n>>>>>>> f1\n";
        let hunks = parse_hunks(content);
        assert_eq!(hunks[0].ours, ["à moi"]);
        assert_eq!(hunks[0].theirs, ["à eux"]);
    }
}
