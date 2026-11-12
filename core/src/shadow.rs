//! V1.5 — Mémoire locale : les branches fantômes.
//!
//! Chaque branche a son **ombre** : une suite de sauvegardes automatiques de son
//! dossier de travail, y compris le travail jamais commité. Elle protège contre
//! ce qu'on fait HORS de rewind (`git reset --hard`, « resync » d'un autre outil…).
//!
//! ```text
//! main ──●──●
//!            \
//! f1          ●────────●             ← vrais commits
//!              \        \
//! ombre de f1   ○──○──○──○──○──○     ← sauvegardes automatiques
//! ```
//!
//! ## Où c'est rangé
//!
//! - `refs/rewind/shadow/<branche>` : l'ombre d'une branche vivante. Ce n'est
//!   jamais une vraie branche : pas de pollution de la liste, pas d'envoi par
//!   erreur avec un push, pas de collision de noms.
//! - `refs/rewind/trash/<branche>/<date>` : l'ombre d'une branche supprimée,
//!   gardée 7 jours dans la corbeille.
//! - `refs/rewind/kept/<branche>/<date>` : une ombre qu'on a choisi de garder.
//!
//! Chaque sauvegarde est un commit caché : son arbre est le dossier de travail,
//! son premier parent la sauvegarde précédente. Quand la branche reçoit un vrai
//! commit, la sauvegarde suivante l'ajoute comme parent : l'ombre s'y « raccroche ».

use std::fs;

use crate::git::{GitError, Repo};
use crate::snapshot::RestorePreview;

const SHADOW_PREFIX: &str = "refs/rewind/shadow/";
const TRASH_PREFIX: &str = "refs/rewind/trash/";
const KEPT_PREFIX: &str = "refs/rewind/kept/";
const SAVE_SUBJECT: &str = "rewind autosave";

/// Durée de vie d'une ombre dans la corbeille.
pub const TRASH_DAYS: u64 = 7;

/// Une sauvegarde automatique.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowSave {
    pub commit: String,
    pub short: String,
    /// Date de la sauvegarde (secondes Unix).
    pub timestamp: u64,
    /// Branche sauvegardée.
    pub branch: String,
    /// Dernier vrai commit de la branche au moment de la sauvegarde.
    pub head: String,
}

/// Une ombre dont la branche a été supprimée.
#[derive(Debug, Clone, PartialEq)]
pub struct TrashEntry {
    pub reference: String,
    pub branch: String,
    /// Date de mise à la corbeille (secondes Unix).
    pub deleted_at: u64,
    /// Vrai si l'utilisateur a choisi de la garder au-delà de 7 jours.
    pub kept: bool,
    /// Sa dernière sauvegarde.
    pub save: ShadowSave,
}

impl Repo {
    /// Sauvegarde le dossier de travail dans l'ombre de la branche actuelle,
    /// seulement s'il y a du travail non commité ET qu'il a changé depuis la
    /// dernière sauvegarde. Ne touche à rien d'autre.
    pub fn autosave(&self) -> Result<Option<ShadowSave>, GitError> {
        // HEAD détachée ou dépôt sans commit : pas d'ombre.
        let (Some(branch), Some(head)) = (self.current_branch(), self.head_commit()) else {
            return Ok(None);
        };
        let tree = self.worktree_tree()?;
        let head_tree = self.tree_of(&head)?;
        let reference = format!("{SHADOW_PREFIX}{branch}");
        let previous = self
            .run(&["rev-parse", "-q", "--verify", &reference])
            .ok()
            .map(|s| s.trim().to_string());

        // Rien de non commité, ou rien de nouveau depuis la dernière sauvegarde.
        if tree == head_tree {
            return Ok(None);
        }
        if let Some(previous) = &previous {
            if self.tree_of(previous)? == tree {
                return Ok(None);
            }
        }

        let mut parents: Vec<&str> = Vec::new();
        if let Some(previous) = &previous {
            parents.push(previous);
        }
        // Raccrocher l'ombre au vrai commit s'il est nouveau pour elle.
        let head_known = previous.as_deref().is_some_and(|previous| {
            self.run(&["merge-base", "--is-ancestor", &head, previous])
                .is_ok()
        });
        if !head_known {
            parents.push(&head);
        }

        let message = format!("{SAVE_SUBJECT}: {branch}\n\nhead: {head}\n");
        let commit = self.commit_tree(&tree, &parents, &message)?;
        self.run(&["update-ref", &reference, &commit])?;

        Ok(self.shadow_saves(&branch, 1)?.into_iter().next())
    }

    /// Les branches qui ont une ombre.
    pub fn shadows(&self) -> Result<Vec<String>, GitError> {
        let output = self.run(&[
            "for-each-ref",
            "--format=%(refname)",
            SHADOW_PREFIX.trim_end_matches('/'),
        ])?;
        Ok(output
            .lines()
            .filter_map(|r| r.strip_prefix(SHADOW_PREFIX))
            .map(str::to_string)
            .collect())
    }

    /// Les sauvegardes de l'ombre d'une branche, de la plus récente à la plus ancienne.
    pub fn shadow_saves(&self, branch: &str, limit: usize) -> Result<Vec<ShadowSave>, GitError> {
        self.saves_from(&format!("{SHADOW_PREFIX}{branch}"), limit)
    }

    /// Ce que changerait la restauration d'une sauvegarde.
    pub fn preview_shadow(&self, save: &ShadowSave) -> Result<RestorePreview, GitError> {
        self.preview_restore(&self.files_as_snapshot(&self.tree_of(&save.commit)?)?)
    }

    /// Remet tout le dossier de travail comme dans la sauvegarde.
    /// Les commits et l'index ne bougent pas. Annulable.
    pub fn restore_shadow(&self, save: &ShadowSave) -> Result<String, GitError> {
        let target = self.files_as_snapshot(&self.tree_of(&save.commit)?)?;
        self.perform(
            format!(
                "Restaurer la sauvegarde auto {} ({})",
                save.short, save.branch
            ),
            |repo| repo.restore(&target),
        )
    }

    /// Remet un seul fichier comme dans la sauvegarde, sans toucher aux autres.
    /// Si le fichier n'existait pas dans la sauvegarde, il est supprimé. Annulable.
    pub fn restore_file_from_save(
        &self,
        save: &ShadowSave,
        path: &str,
    ) -> Result<String, GitError> {
        let in_save = self
            .run(&["cat-file", "-e", &format!("{}:{path}", save.commit)])
            .is_ok();
        self.perform(
            format!("Restaurer {path} depuis la sauvegarde auto {}", save.short),
            |repo| {
                if in_save {
                    repo.run(&[
                        "restore",
                        &format!("--source={}", save.commit),
                        "--worktree",
                        "--",
                        path,
                    ])
                    .map(drop)
                } else {
                    fs::remove_file(repo.root().join(path)).map_err(GitError::from)
                }
            },
        )
    }

    /// Range dans la corbeille les ombres des branches supprimées ou fusionnées, et vide la
    /// corbeille de ce qui y est depuis plus de 7 jours (sauf les ombres gardées).
    /// `now` : l'heure actuelle en secondes Unix (paramètre, pour pouvoir le tester).
    pub fn sweep_shadows(&self, now: u64) -> Result<(), GitError> {
        // Au passage : les branches supprimées hors de rewind restent sur la carte.
        self.detect_deleted_branches(now)?;

        let branches: Vec<String> = self
            .local_branch_refs()?
            .into_iter()
            .filter_map(|(name, _)| name.strip_prefix("refs/heads/").map(str::to_string))
            .collect();

        // Les branches fusionnées dans leur parent : leur travail y est, leur ombre
        // peut partir à la corbeille (7 jours pour changer d'avis). Sauf la branche
        // actuelle : on est peut-être en train de la continuer, et sa prochaine
        // sauvegarde repartirait aussitôt à la corbeille.
        let merged: Vec<String> = self
            .branches()?
            .into_iter()
            .filter(|b| b.merged_into.is_some() && !b.is_current)
            .map(|b| b.name)
            .collect();

        for branch in self.shadows()? {
            if !branches.contains(&branch) || merged.contains(&branch) {
                let from = format!("{SHADOW_PREFIX}{branch}");
                self.move_ref(&from, &format!("{TRASH_PREFIX}{branch}/{now}"))?;
            }
        }

        for entry in self.trash()? {
            if !entry.kept && entry.deleted_at + TRASH_DAYS * 24 * 60 * 60 < now {
                self.run(&["update-ref", "-d", &entry.reference])?;
            }
        }
        Ok(())
    }

    /// Les ombres en corbeille et celles qu'on a gardées, les plus récentes d'abord.
    pub fn trash(&self) -> Result<Vec<TrashEntry>, GitError> {
        let output = self.run(&[
            "for-each-ref",
            "--format=%(refname)",
            TRASH_PREFIX.trim_end_matches('/'),
            KEPT_PREFIX.trim_end_matches('/'),
        ])?;
        let mut entries = Vec::new();
        for reference in output.lines() {
            let (kept, rest) = match reference.strip_prefix(TRASH_PREFIX) {
                Some(rest) => (false, rest),
                None => match reference.strip_prefix(KEPT_PREFIX) {
                    Some(rest) => (true, rest),
                    None => continue,
                },
            };
            // « <branche>/<date> » : la date est le dernier morceau.
            let Some((branch, date)) = rest.rsplit_once('/') else {
                continue;
            };
            let Some(save) = self.saves_from(reference, 1)?.into_iter().next() else {
                continue;
            };
            entries.push(TrashEntry {
                reference: reference.to_string(),
                branch: branch.to_string(),
                deleted_at: date.parse().unwrap_or_default(),
                kept,
                save,
            });
        }
        // `Reverse` : tri du plus récent au plus ancien.
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.deleted_at));
        Ok(entries)
    }

    /// Garde une ombre de la corbeille au-delà de 7 jours.
    pub fn keep_shadow(&self, entry: &TrashEntry) -> Result<(), GitError> {
        if entry.kept {
            return Ok(());
        }
        let to = format!("{KEPT_PREFIX}{}/{}", entry.branch, entry.deleted_at);
        self.move_ref(&entry.reference, &to)
    }

    /// Recrée la branche supprimée, sur son dernier vrai commit.
    pub fn restore_branch_from_trash(&self, entry: &TrashEntry) -> Result<String, GitError> {
        self.create_branch(&entry.branch, &entry.save.head)
    }

    /// Lit les sauvegardes en remontant les premiers parents depuis `reference`,
    /// jusqu'au premier commit qui n'est pas une sauvegarde.
    fn saves_from(&self, reference: &str, limit: usize) -> Result<Vec<ShadowSave>, GitError> {
        // `%x1e` sépare les commits : le message complet (%B) tient sur plusieurs lignes.
        let output = match self.run(&[
            "log",
            "--first-parent",
            "--format=%H%x00%h%x00%ct%x00%B%x1e",
            reference,
            "--",
        ]) {
            Ok(output) => output,
            Err(_) => return Ok(Vec::new()), // Pas encore d'ombre.
        };

        let mut saves = Vec::new();
        for record in output.split('\x1e') {
            let mut fields = record.trim_start_matches('\n').split('\0');
            let (Some(commit), Some(short), Some(timestamp), Some(message)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Some(branch) = message
                .lines()
                .next()
                .and_then(|subject| subject.strip_prefix(&format!("{SAVE_SUBJECT}: ")))
            else {
                break; // On a atteint un vrai commit : fin de l'ombre.
            };
            let head = message
                .lines()
                .find_map(|line| line.strip_prefix("head: "))
                .unwrap_or_default();
            saves.push(ShadowSave {
                commit: commit.to_string(),
                short: short.to_string(),
                timestamp: timestamp.parse().unwrap_or_default(),
                branch: branch.to_string(),
                head: head.trim().to_string(),
            });
            if saves.len() == limit {
                break;
            }
        }
        Ok(saves)
    }

    fn tree_of(&self, commit: &str) -> Result<String, GitError> {
        Ok(self
            .run(&["rev-parse", &format!("{commit}^{{tree}}")])?
            .trim()
            .to_string())
    }

    /// Renomme une référence cachée (créer la nouvelle, supprimer l'ancienne).
    fn move_ref(&self, from: &str, to: &str) -> Result<(), GitError> {
        let commit = self.run(&["rev-parse", from])?.trim().to_string();
        self.run(&["update-ref", to, &commit])?;
        self.run(&["update-ref", "-d", from]).map(drop)
    }
}
