//! Points de sauvegarde (snapshots) : la machine à remonter le temps.
//!
//! ## Comment ça marche
//!
//! Un snapshot photographie trois choses, **sans toucher aux fichiers de l'utilisateur** :
//! 1. **HEAD** : la branche actuelle et son commit ;
//! 2. **l'index** : ce qui est prêt à être commité ;
//! 3. **le dossier de travail**, y compris les fichiers non suivis
//!    (mais pas ceux ignorés par `.gitignore`).
//!
//! Tout est stocké sous forme d'objets Git ordinaires, dans un commit caché
//! référencé par `refs/rewind/snapshots/<id>`. Ce commit n'apparaît dans aucune
//! branche, mais Git le conserve tant que la référence existe.
//!
//! ```text
//! refs/rewind/snapshots/<id>
//!   └─ commit "snapshot"  (arbre = dossier de travail, message = métadonnées)
//!        ├─ parent 1 : commit "index"  (arbre = index)
//!        └─ parent 2 : ancien HEAD     (s'il existe, pour qu'il ne soit jamais effacé)
//! ```

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::git::{execute, GitError, Repo};

const SNAPSHOT_PREFIX: &str = "refs/rewind/snapshots/";

/// Identité utilisée pour les commits internes de rewind,
/// pour ne pas dépendre de la configuration de l'utilisateur.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "rewind"),
    ("GIT_AUTHOR_EMAIL", "rewind@localhost"),
    ("GIT_COMMITTER_NAME", "rewind"),
    ("GIT_COMMITTER_EMAIL", "rewind@localhost"),
];

/// Un point de sauvegarde.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Référence Git du snapshot, par exemple `refs/rewind/snapshots/1731234567`.
    pub reference: String,
    /// Branche active (`refs/heads/main`), `None` si HEAD était détachée.
    pub head_ref: Option<String>,
    /// Commit actuel, `None` si le dépôt n'avait encore aucun commit.
    pub head: Option<String>,
    index_tree: String,
    worktree_tree: String,
}

impl Repo {
    /// Crée un point de sauvegarde de l'état actuel.
    pub fn snapshot(&self, label: &str) -> Result<Snapshot, GitError> {
        let head = self.head_commit();
        let head_ref = self.head_ref();

        // `write-tree` transforme l'index en "arbre" Git. Il échoue s'il y a des conflits.
        let index_tree = self
            .run(&["write-tree"])
            .map_err(|_| {
                GitError::Refused(
                    "Des fichiers sont en conflit : résous-les avant de continuer.".into(),
                )
            })?
            .trim()
            .to_string();

        let worktree_tree = self.worktree_tree()?;

        // On emballe tout dans des commits cachés.
        let index_commit = self.commit_tree(&index_tree, &[], "rewind: index")?;
        let mut parents = vec![index_commit.as_str()];
        if let Some(head) = &head {
            parents.push(head);
        }
        let message = format!(
            "rewind snapshot: {label}\n\n\
             head: {}\n\
             head-ref: {}\n\
             index-tree: {index_tree}\n\
             worktree-tree: {worktree_tree}\n",
            head.as_deref().unwrap_or("none"),
            head_ref.as_deref().unwrap_or("detached"),
        );
        let snapshot_commit = self.commit_tree(&worktree_tree, &parents, &message)?;

        let reference = format!("{SNAPSHOT_PREFIX}{}", unique_id());
        self.run(&["update-ref", &reference, &snapshot_commit])?;

        Ok(Snapshot {
            reference,
            head_ref,
            head,
            index_tree,
            worktree_tree,
        })
    }

    /// Relit un snapshot à partir de sa référence.
    pub fn load_snapshot(&self, reference: &str) -> Result<Snapshot, GitError> {
        let message = self
            .run(&["log", "-1", "--format=%B", reference, "--"])
            .map_err(|_| GitError::Refused(format!("Le point de sauvegarde {reference} est introuvable.")))?;

        let field = |key: &str| -> Result<String, GitError> {
            message
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .map(|value| value.trim().to_string())
                .ok_or_else(|| GitError::Parse(format!("snapshot sans champ « {key} »")))
        };

        let head = field("head: ")?;
        let head_ref = field("head-ref: ")?;
        Ok(Snapshot {
            reference: reference.to_string(),
            head: (head != "none").then_some(head),
            head_ref: (head_ref != "detached").then_some(head_ref),
            index_tree: field("index-tree: ")?,
            worktree_tree: field("worktree-tree: ")?,
        })
    }

    /// Remet le dépôt exactement dans l'état du snapshot.
    ///
    /// ⚠️ Cette fonction écrase l'état actuel : elle ne doit être appelée
    /// qu'après avoir pris un nouveau snapshot (voir `actions.rs`).
    pub fn restore(&self, snapshot: &Snapshot) -> Result<(), GitError> {
        // 1. HEAD : remettre la bonne branche sur le bon commit.
        match (&snapshot.head_ref, &snapshot.head) {
            (Some(branch), Some(commit)) => {
                self.run(&["update-ref", branch, commit])?;
                self.run(&["symbolic-ref", "HEAD", branch])?;
            }
            (Some(branch), None) => {
                // Le dépôt n'avait aucun commit : la branche ne doit pas exister.
                self.run(&["symbolic-ref", "HEAD", branch])?;
                if self.run(&["rev-parse", "-q", "--verify", branch]).is_ok() {
                    self.run(&["update-ref", "-d", branch])?;
                }
            }
            (None, Some(commit)) => {
                self.run(&["update-ref", "--no-deref", "HEAD", commit])?;
            }
            (None, None) => {
                return Err(GitError::Parse("snapshot sans branche ni commit".into()));
            }
        }

        // 2. Fichiers : on charge l'arbre du dossier de travail dans l'index
        //    (en supprimant les fichiers qui n'y sont pas), puis on réécrit tous les fichiers.
        self.run(&["read-tree", "--reset", "-u", &snapshot.worktree_tree])?;
        self.run(&["checkout-index", "-a", "-f", "-q"])?;

        // 3. Index : on remet ce qui était prêt à être commité, sans toucher aux fichiers.
        self.run(&["read-tree", &snapshot.index_tree])?;
        Ok(())
    }

    /// Supprime un snapshot (utilisé quand l'action qu'il protégeait a échoué).
    pub(crate) fn drop_snapshot(&self, snapshot: &Snapshot) {
        // Si la suppression échoue, ce n'est pas grave : le snapshot reste simplement en place.
        let _ = self.run(&["update-ref", "-d", &snapshot.reference]);
    }

    /// Refuse d'agir pendant un merge, un rebase, etc. : trop risqué pour la V1.
    pub fn ensure_no_operation_in_progress(&self) -> Result<(), GitError> {
        let operations = [
            ("MERGE_HEAD", "un merge"),
            ("CHERRY_PICK_HEAD", "un cherry-pick"),
            ("REVERT_HEAD", "un revert"),
            ("rebase-merge", "un rebase"),
            ("rebase-apply", "un rebase"),
        ];
        for (file, name) in operations {
            if self.git_path(file)?.exists() {
                return Err(GitError::Refused(format!(
                    "Impossible pendant {name} en cours : termine-le ou annule-le d'abord."
                )));
            }
        }
        Ok(())
    }

    fn head_commit(&self) -> Option<String> {
        self.run(&["rev-parse", "-q", "--verify", "HEAD^{commit}"])
            .ok()
            .map(|s| s.trim().to_string())
    }

    fn head_ref(&self) -> Option<String> {
        self.run(&["symbolic-ref", "-q", "HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// Construit l'arbre du dossier de travail complet.
    ///
    /// Astuce : on travaille sur une **copie temporaire de l'index**
    /// (variable `GIT_INDEX_FILE`), donc le vrai index n'est jamais modifié.
    fn worktree_tree(&self) -> Result<String, GitError> {
        let real_index = self.git_path("index")?;
        let temp_index = self.git_path("rewind-temp-index")?;

        if real_index.exists() {
            fs::copy(&real_index, &temp_index)?;
        } else {
            let _ = fs::remove_file(&temp_index);
        }

        let result = self.write_tree_with_index(&temp_index);
        let _ = fs::remove_file(&temp_index);
        result
    }

    fn write_tree_with_index(&self, index: &Path) -> Result<String, GitError> {
        let add = ["add", "-A"];
        let mut cmd = self.command(&add);
        cmd.env("GIT_INDEX_FILE", index);
        execute(cmd, &add)?;

        let write = ["write-tree"];
        let mut cmd = self.command(&write);
        cmd.env("GIT_INDEX_FILE", index);
        Ok(execute(cmd, &write)?.trim().to_string())
    }

    fn commit_tree(&self, tree: &str, parents: &[&str], message: &str) -> Result<String, GitError> {
        let mut args = vec!["commit-tree", tree];
        for parent in parents {
            args.push("-p");
            args.push(parent);
        }
        args.push("-m");
        args.push(message);

        let mut cmd = self.command(&args);
        for (key, value) in IDENTITY {
            cmd.env(key, value);
        }
        Ok(execute(cmd, &args)?.trim().to_string())
    }
}

/// Identifiant unique basé sur l'heure, en nanosecondes.
fn unique_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    nanos.to_string()
}
