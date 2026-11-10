//! V2 — Assembler des versions de fonctionnalités qui n'ont jamais coexisté.
//!
//! Exemple : « je veux la fonctionnalité 1 telle qu'elle était à la version 2,
//! avec la fonctionnalité 2 à la version 3 ». Ces deux versions n'ont jamais été
//! ensemble dans le code. rewind :
//! 1. crée une **branche d'essai** à partir de F1 v2 ;
//! 2. y fusionne F2 v3 ;
//! 3. montre d'abord un aperçu (conflits, fichiers), calculé sans rien toucher.
//!
//! Les branches d'origine ne sont jamais modifiées. Tout se fait en une seule
//! action protégée par `perform` : un seul `u` annule l'ensemble. S'il y a des
//! conflits, la fusion reste en cours et la résolution (`conflicts.rs`) prend le relais.
//!
//! Limite (la V3 s'en chargera) : Git combine le *texte*. Si F2 v3 a besoin d'un
//! code qui n'existe que dans F1 v3, l'assemblage sera sans conflit mais ne
//! compilera pas : il faut lancer les tests sur la branche d'essai.

use crate::git::{execute, GitError, Repo};
use crate::merge::MergePreview;

impl Repo {
    /// Ce que donnerait l'assemblage de `second` dans `first`, sans rien toucher.
    pub fn assembly_preview(
        &self,
        first: &str,
        first_label: &str,
        second: &str,
        second_label: &str,
    ) -> Result<MergePreview, GitError> {
        self.preview_between(first, first_label, second, second_label)
    }

    /// Crée la branche d'essai `name` à partir de `first` (une version de la
    /// branche `first_branch`), puis y fusionne `second`. Annulable d'un coup.
    pub fn assemble(
        &self,
        name: &str,
        first_branch: &str,
        first: &str,
        first_label: &str,
        second: &str,
        second_label: &str,
    ) -> Result<String, GitError> {
        // Mêmes vérifications que pour créer une branche puis fusionner.
        if self.branches()?.iter().any(|b| b.name == name) {
            return Err(GitError::Refused(format!("La branche {name} existe déjà.")));
        }
        if self.run(&["check-ref-format", "--branch", name]).is_err() || name.starts_with('-') {
            return Err(GitError::Refused(format!(
                "« {name} » n'est pas un nom de branche valide."
            )));
        }
        let status = self.status()?;
        if status.staged().count() + status.unstaged().count() + status.conflicts().count() > 0 {
            return Err(GitError::Refused(
                "Tu as des modifications non commitées : fais un commit (ou annule-les) \
                 avant d'assembler."
                    .into(),
            ));
        }
        let preview = self.assembly_preview(first, first_label, second, second_label)?;

        let description =
            format!("Assembler {first_label} + {second_label} dans la branche {name}");
        let message = format!("Assembler {first_label} + {second_label}");
        self.perform(description.clone(), |repo| {
            repo.run(&["branch", name, first])?;
            // La branche d'essai apparaît sous la fonctionnalité de départ dans l'arbre.
            repo.run(&[
                "config",
                &format!("branch.{name}.rewindParent"),
                first_branch,
            ])?;
            repo.run(&["switch", "-q", name])?;

            let mut args = vec!["merge", "-q", "--no-edit", "-m", &message];
            if preview.whitespace_resolved {
                args.extend(["-X", "ignore-space-change"]);
            }
            args.push(second);
            let mut cmd = repo.command(&args);
            cmd.env("LC_ALL", "C");
            if let Err(error) = execute(cmd, &args) {
                // Des conflits : la fusion reste en cours, pour les résoudre.
                if !repo.git_path("MERGE_HEAD")?.exists() {
                    return Err(error);
                }
                repo.save_merge_info(second_label, name, &[])?;
            }
            Ok(())
        })
    }
}
