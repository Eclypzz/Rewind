//! V2 — Fusionner une branche dans la branche actuelle, avec un aperçu.
//!
//! ## L'aperçu, sans rien toucher
//!
//! `git merge-tree --write-tree` fait la fusion **en mémoire** : il calcule
//! l'arbre de fichiers résultant et la liste des conflits, sans toucher au
//! dossier de travail, à l'index ni aux branches. rewind s'en sert pour montrer,
//! avant d'agir, les commits apportés, les fichiers qui vont changer et les
//! conflits éventuels.
//!
//! ## Trois cas
//!
//! ```text
//! À jour        : main contient déjà tout ce qu'a f1          → rien à faire
//! Avance rapide : seule f1 a avancé  main ──●  f1 ──●──●      → main avance jusqu'à f1
//! Fusion        : les deux ont avancé                         → commit de fusion
//! ```
//!
//! ## Les faux conflits
//!
//! Si les seules différences en conflit sont des espaces (indentation, espaces en
//! fin de ligne), rewind refait la simulation en ignorant les changements d'espaces
//! (`-X ignore-space-change`) : le vrai changement de l'autre côté est gardé.
//!
//! ## Les vrais conflits
//!
//! Ils sont annoncés dans l'aperçu, et rewind refuse alors de lancer la fusion :
//! jamais de dossier laissé à moitié fusionné. La résolution des conflits dans
//! rewind est une étape à venir de la V2.

use crate::git::{execute, GitError, Repo};
use crate::status::Change;

/// Option de fusion qui ignore les changements d'espaces seuls.
const IGNORE_SPACES: &str = "ignore-space-change";

/// Le type de fusion qui va avoir lieu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeKind {
    /// La branche actuelle contient déjà tout : rien à faire.
    UpToDate,
    /// Seule la branche fusionnée a avancé : la branche actuelle avance jusqu'à elle.
    FastForward,
    /// Les deux ont avancé : un commit de fusion sera créé.
    Merge,
}

/// Ce que va faire une fusion, calculé sans rien toucher.
#[derive(Debug, Clone, PartialEq)]
pub struct MergePreview {
    /// Branche (ou commit) fusionnée.
    pub source: String,
    /// Branche actuelle, qui reçoit la fusion.
    pub target: String,
    pub kind: MergeKind,
    /// Titres des commits apportés, du plus ancien au plus récent.
    pub commits: Vec<String>,
    /// Fichiers de la branche actuelle qui vont changer.
    pub changes: Vec<(Change, String)>,
    /// Fichiers en conflit : si la liste n'est pas vide, la fusion est refusée.
    pub conflicts: Vec<String>,
    /// Vrai si des conflits d'espaces seulement ont été réglés automatiquement.
    pub whitespace_resolved: bool,
}

impl Repo {
    /// Calcule ce que ferait la fusion de `source` dans la branche actuelle.
    pub fn merge_preview(&self, source: &str) -> Result<MergePreview, GitError> {
        let target = self.current_branch().ok_or_else(|| {
            GitError::Refused("Tu n'es sur aucune branche (HEAD détachée).".into())
        })?;
        self.preview_between("HEAD", &target, source, source)
    }

    /// Calcule ce que ferait la fusion de `source` dans `ours` (deux commits ou
    /// branches quelconques), sans rien toucher. Les libellés servent à l'affichage.
    pub(crate) fn preview_between(
        &self,
        ours: &str,
        ours_label: &str,
        source: &str,
        source_label: &str,
    ) -> Result<MergePreview, GitError> {
        for commit in [ours, source] {
            if commit.starts_with('-')
                || self
                    .run(&[
                        "rev-parse",
                        "-q",
                        "--verify",
                        &format!("{commit}^{{commit}}"),
                    ])
                    .is_err()
            {
                return Err(GitError::Refused(format!("« {commit} » est introuvable.")));
            }
        }

        let mut preview = MergePreview {
            source: source_label.to_string(),
            target: ours_label.to_string(),
            kind: MergeKind::Merge,
            commits: Vec::new(),
            changes: Vec::new(),
            conflicts: Vec::new(),
            whitespace_resolved: false,
        };

        if self.is_ancestor(source, ours) {
            preview.kind = MergeKind::UpToDate;
            return Ok(preview);
        }

        preview.commits = self
            .run(&[
                "log",
                "--reverse",
                "--format=%s",
                &format!("{ours}..{source}"),
                "--",
            ])?
            .lines()
            .map(str::to_string)
            .collect();

        let result_tree = if self.is_ancestor(ours, source) {
            preview.kind = MergeKind::FastForward;
            self.run(&["rev-parse", &format!("{source}^{{tree}}")])?
                .trim()
                .to_string()
        } else {
            let (tree, conflicts) = self.simulate_merge(ours, source, None)?;
            if conflicts.is_empty() {
                tree
            } else {
                // Peut-être de faux conflits : on réessaie en ignorant les espaces.
                let (tree_ws, conflicts_ws) =
                    self.simulate_merge(ours, source, Some(IGNORE_SPACES))?;
                if conflicts_ws.is_empty() {
                    preview.whitespace_resolved = true;
                    tree_ws
                } else {
                    preview.conflicts = conflicts_ws;
                    tree_ws
                }
            }
        };

        let ours_tree = self
            .run(&["rev-parse", &format!("{ours}^{{tree}}")])?
            .trim()
            .to_string();
        preview.changes = self.diff_trees(&ours_tree, &result_tree)?;
        Ok(preview)
    }

    /// Fusionne `source` dans la branche actuelle. Annulable.
    pub fn merge(&self, source: &str) -> Result<String, GitError> {
        let preview = self.merge_preview(source)?;
        if preview.kind == MergeKind::UpToDate {
            return Ok(format!(
                "{} contient déjà tout le travail de {source}",
                preview.target
            ));
        }

        let status = self.status()?;
        if status.staged().count() + status.unstaged().count() + status.conflicts().count() > 0 {
            return Err(GitError::Refused(
                "Tu as des modifications non commitées : fais un commit (ou annule-les) \
                 avant de fusionner."
                    .into(),
            ));
        }
        if !preview.conflicts.is_empty() {
            return Err(GitError::Refused(format!(
                "La fusion créerait {} conflit(s) : {}. Rien n'a été touché.",
                preview.conflicts.len(),
                preview.conflicts.join(", ")
            )));
        }

        let description = format!("Fusionner {source} dans {}", preview.target);
        self.perform(description.clone(), |repo| {
            let mut args = vec!["merge", "-q", "--no-edit", "-m", &description];
            if preview.whitespace_resolved {
                args.extend(["-X", IGNORE_SPACES]);
            }
            args.push(source);
            let mut cmd = repo.command(&args);
            cmd.env("LC_ALL", "C");
            if let Err(error) = execute(cmd, &args) {
                // Ne jamais laisser une fusion à moitié faite.
                let _ = repo.run(&["merge", "--abort"]);
                return Err(error);
            }
            Ok(())
        })
    }

    /// Simule la fusion de `source` dans `ours`, en mémoire :
    /// (arbre résultant, fichiers en conflit).
    fn simulate_merge(
        &self,
        ours: &str,
        source: &str,
        option: Option<&str>,
    ) -> Result<(String, Vec<String>), GitError> {
        let mut args = vec!["merge-tree", "--write-tree", "--name-only"];
        if let Some(option) = option {
            args.extend(["-X", option]);
        }
        args.extend([ours, source]);

        // Ici, un code de retour 1 n'est pas une erreur : il signale des conflits.
        let output = self
            .command(&args)
            .output()
            .map_err(|e| GitError::Io(e.to_string()))?;
        let conflicted = match output.status.code() {
            Some(0) => false,
            Some(1) => true,
            _ => {
                return Err(GitError::CommandFailed {
                    command: format!("git {}", args.join(" ")),
                    stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
                })
            }
        };

        // Sortie : l'arbre sur la 1re ligne, puis (en cas de conflit) les fichiers
        // en conflit jusqu'à une ligne vide, puis des messages d'information.
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut lines = stdout.lines();
        let tree = lines.next().unwrap_or_default().trim().to_string();
        let mut conflicts: Vec<String> = Vec::new();
        if conflicted {
            for line in lines.take_while(|l| !l.is_empty()) {
                if !conflicts.iter().any(|c| c == line) {
                    conflicts.push(line.to_string());
                }
            }
        }
        Ok((tree, conflicts))
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> bool {
        self.run(&["merge-base", "--is-ancestor", ancestor, descendant])
            .is_ok()
    }
}
