//! Points de sauvegarde (snapshots) : la machine à remonter le temps.
//!
//! ## Comment ça marche
//!
//! Un snapshot photographie quatre choses, **sans toucher aux fichiers de l'utilisateur** :
//! 1. **HEAD** : la branche actuelle et son commit ;
//! 2. **les branches locales** : leur nom et leur commit ;
//! 3. **l'index** : ce qui est prêt à être commité ;
//! 4. **le dossier de travail**, y compris les fichiers non suivis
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
//!        ├─ parent 2 : ancien HEAD     (s'il existe)
//!        └─ parents suivants : le commit de chaque branche locale
//! ```
//!
//! Les parents servent à garder ces commits en vie : tant que le snapshot existe,
//! Git ne peut pas effacer le travail d'une branche supprimée.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::git::{execute, GitError, Repo};
use crate::status::Change;

const SNAPSHOT_PREFIX: &str = "refs/rewind/snapshots/";

/// Message laissé dans le reflog quand rewind déplace une branche ou HEAD :
/// l'historique Git (voir `recovery.rs`) le reconnaît et l'affiche comme tel.
const REFLOG_MESSAGE: &str = "rewind: retour en arrière";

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
    /// Branches locales : (`refs/heads/nom`, commit).
    /// `None` pour un ancien snapshot pris avant que rewind ne les enregistre.
    branches: Option<Vec<(String, String)>>,
    /// Filiations notées par rewind : (branche, parent). Restaurées avec les branches.
    parents: Vec<(String, String)>,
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
        let branches = self.local_branch_refs()?;
        let filiations = self.rewind_parents()?;

        // On emballe tout dans des commits cachés.
        let index_commit = self.commit_tree(&index_tree, &[], "rewind: index")?;
        let mut parents = vec![index_commit.as_str()];
        if let Some(head) = &head {
            parents.push(head);
        }
        for (_, commit) in &branches {
            // Un même commit ne doit apparaître qu'une fois comme parent.
            if !parents.contains(&commit.as_str()) {
                parents.push(commit);
            }
        }

        let mut message = format!(
            "rewind snapshot: {label}\n\n\
             head: {}\n\
             head-ref: {}\n\
             index-tree: {index_tree}\n\
             worktree-tree: {worktree_tree}\n\
             branches: recorded\n",
            head.as_deref().unwrap_or("none"),
            head_ref.as_deref().unwrap_or("detached"),
        );
        for (name, commit) in &branches {
            message.push_str(&format!("branch: {name} {commit}\n"));
        }
        for (branch, parent) in &filiations {
            message.push_str(&format!("parent: {branch} {parent}\n"));
        }
        let snapshot_commit = self.commit_tree(&worktree_tree, &parents, &message)?;

        let reference = format!("{SNAPSHOT_PREFIX}{}", unique_id());
        self.run(&["update-ref", &reference, &snapshot_commit])?;

        Ok(Snapshot {
            reference,
            head_ref,
            head,
            branches: Some(branches),
            parents: filiations,
            index_tree,
            worktree_tree,
        })
    }

    /// Un « snapshot » qui n'en est pas un : l'état d'un commit (fichiers suivis et
    /// index = ceux du commit), sur la branche actuelle, en gardant les fichiers
    /// non suivis actuels. Il sert à ramener la branche sur ce commit avec `restore`.
    pub(crate) fn commit_as_snapshot(&self, commit: &str) -> Result<Snapshot, GitError> {
        let tree = self
            .run(&["rev-parse", "--verify", &format!("{commit}^{{tree}}")])
            .map_err(|_| GitError::Refused(format!("Le commit {commit} est introuvable.")))?
            .trim()
            .to_string();
        let commit = self
            .run(&["rev-parse", "--verify", &format!("{commit}^{{commit}}")])?
            .trim()
            .to_string();
        let worktree_tree = self.tree_with_untracked(&tree)?;
        Ok(Snapshot {
            reference: commit.clone(),
            head_ref: self.head_ref(),
            head: Some(commit),
            // Les autres branches ne bougent pas.
            branches: None,
            parents: Vec::new(),
            index_tree: tree,
            worktree_tree,
        })
    }

    /// Un « snapshot » qui remet seulement les fichiers d'un arbre : HEAD, les
    /// branches et l'index restent tels qu'ils sont. Sert à restaurer une
    /// sauvegarde automatique (voir `shadow.rs`).
    pub(crate) fn files_as_snapshot(&self, tree: &str) -> Result<Snapshot, GitError> {
        let index_tree = self.run(&["write-tree"])?.trim().to_string();
        Ok(Snapshot {
            reference: tree.to_string(),
            head_ref: self.head_ref(),
            head: self.head_commit(),
            branches: None,
            parents: Vec::new(),
            index_tree,
            worktree_tree: tree.to_string(),
        })
    }

    /// L'arbre `tree` complété par les fichiers non suivis actuels
    /// (toujours sur une copie temporaire de l'index : le vrai n'est pas touché).
    fn tree_with_untracked(&self, tree: &str) -> Result<String, GitError> {
        let untracked = self.run(&["ls-files", "-z", "--others", "--exclude-standard"])?;
        let files: Vec<&str> = untracked.split('\0').filter(|f| !f.is_empty()).collect();
        if files.is_empty() {
            return Ok(tree.to_string());
        }

        let temp_index = self.git_path("rewind-temp-index")?;
        let result = (|| {
            let with_index = |args: &[&str]| {
                let mut cmd = self.command(args);
                cmd.env("GIT_INDEX_FILE", &temp_index);
                execute(cmd, args)
            };
            with_index(&["read-tree", tree])?;
            let mut add = vec!["add", "--"];
            add.extend(&files);
            with_index(&add)?;
            Ok(with_index(&["write-tree"])?.trim().to_string())
        })();
        let _ = fs::remove_file(&temp_index);
        result
    }

    /// Branches locales : (`refs/heads/nom`, commit), triées par nom.
    pub(crate) fn local_branch_refs(&self) -> Result<Vec<(String, String)>, GitError> {
        let output = self.run(&[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/heads",
        ])?;
        Ok(output
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(name, commit)| (name.to_string(), commit.to_string()))
            .collect())
    }

    /// Relit un snapshot à partir de sa référence.
    pub fn load_snapshot(&self, reference: &str) -> Result<Snapshot, GitError> {
        let message = self
            .run(&["log", "-1", "--format=%B", reference, "--"])
            .map_err(|_| {
                GitError::Refused(format!(
                    "Le point de sauvegarde {reference} est introuvable."
                ))
            })?;

        let field = |key: &str| -> Result<String, GitError> {
            message
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .map(|value| value.trim().to_string())
                .ok_or_else(|| GitError::Parse(format!("snapshot sans champ « {key} »")))
        };

        let head = field("head: ")?;
        let head_ref = field("head-ref: ")?;
        // Lignes « clé: valeur1 valeur2 », par exemple « branch: refs/heads/f1 a1b2c3 ».
        let pairs = |key: &str| -> Vec<(String, String)> {
            message
                .lines()
                .filter_map(|line| line.strip_prefix(key))
                .filter_map(|value| value.trim().split_once(' '))
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        };
        let branches = message
            .contains("\nbranches: recorded")
            .then(|| pairs("branch: "));
        Ok(Snapshot {
            reference: reference.to_string(),
            head: (head != "none").then_some(head),
            head_ref: (head_ref != "detached").then_some(head_ref),
            branches,
            parents: pairs("parent: "),
            index_tree: field("index-tree: ")?,
            worktree_tree: field("worktree-tree: ")?,
        })
    }

    /// Les commits déjà envoyés que restaurer ce snapshot retirerait d'une branche,
    /// du plus récent au plus ancien. « Envoyé » : contenu dans la branche distante
    /// que suit cette branche ; une branche jamais envoyée n'a donc rien à protéger.
    pub(crate) fn pushed_commits_removed_by(
        &self,
        target: &Snapshot,
    ) -> Result<Vec<String>, GitError> {
        // Les branches que la restauration déplace : toutes celles enregistrées, ou
        // seulement la branche actuelle (retour sur un commit de l'historique).
        let moved: Vec<(String, String)> = match (&target.branches, &target.head_ref, &target.head)
        {
            (Some(saved), _, _) => saved.clone(),
            (None, Some(branch), Some(head)) => vec![(branch.clone(), head.clone())],
            _ => Vec::new(),
        };
        let mut pushed: Vec<String> = Vec::new();
        for (reference, target_tip) in moved {
            let Ok(tip) = self.run(&["rev-parse", "-q", "--verify", &reference]) else {
                continue;
            };
            let tip = tip.trim();
            let Some(name) = reference.strip_prefix("refs/heads/") else {
                continue;
            };
            if tip == target_tip {
                continue;
            }
            // `nom@{upstream}` : la branche distante suivie, si elle existe.
            let Ok(upstream) = self.run(&[
                "rev-parse",
                "--abbrev-ref",
                "--symbolic-full-name",
                &format!("{name}@{{upstream}}"),
            ]) else {
                continue;
            };
            for commit in self.pushed_between(&target_tip, tip, upstream.trim())? {
                if !pushed.contains(&commit) {
                    pushed.push(commit);
                }
            }
        }
        Ok(pushed)
    }

    /// Remet le dépôt exactement dans l'état du snapshot.
    ///
    /// ⚠️ Cette fonction écrase l'état actuel : elle ne doit être appelée
    /// qu'après avoir pris un nouveau snapshot (voir `actions.rs`).
    pub fn restore(&self, snapshot: &Snapshot) -> Result<(), GitError> {
        // 0. Arbre du dossier de travail actuel, fichiers non suivis compris :
        //    il servira à supprimer les fichiers qui n'existaient pas au moment du snapshot.
        let current_tree = self.worktree_tree()?;

        // 1. Branches : remettre chacune sur son commit, recréer celles qui ont été
        //    supprimées et retirer celles qui n'existaient pas encore.
        //    (Les branches retirées restent dans le snapshot pris juste avant.)
        if let Some(saved) = &snapshot.branches {
            for (name, _) in self.local_branch_refs()? {
                if !saved.iter().any(|(saved_name, _)| *saved_name == name) {
                    self.run(&["update-ref", "-m", REFLOG_MESSAGE, "-d", &name])?;
                }
            }
            for (name, commit) in saved {
                self.run(&["update-ref", "-m", REFLOG_MESSAGE, name, commit])?;
            }
            self.set_rewind_parents(&snapshot.parents)?;
        }

        // 2. HEAD : remettre la bonne branche sur le bon commit.
        match (&snapshot.head_ref, &snapshot.head) {
            (Some(branch), Some(commit)) => {
                self.run(&["update-ref", "-m", REFLOG_MESSAGE, branch, commit])?;
                self.run(&["symbolic-ref", "-m", REFLOG_MESSAGE, "HEAD", branch])?;
            }
            (Some(branch), None) => {
                // Le dépôt n'avait aucun commit : la branche ne doit pas exister.
                self.run(&["symbolic-ref", "-m", REFLOG_MESSAGE, "HEAD", branch])?;
                if self.run(&["rev-parse", "-q", "--verify", branch]).is_ok() {
                    self.run(&["update-ref", "-m", REFLOG_MESSAGE, "-d", branch])?;
                }
            }
            (None, Some(commit)) => {
                self.run(&[
                    "update-ref",
                    "-m",
                    REFLOG_MESSAGE,
                    "--no-deref",
                    "HEAD",
                    commit,
                ])?;
            }
            (None, None) => {
                return Err(GitError::Parse("snapshot sans branche ni commit".into()));
            }
        }

        // 3. Fichiers : on charge d'abord l'état actuel complet dans l'index, puis on passe
        //    à l'arbre du snapshot avec `-u`. Git met alors à jour les fichiers modifiés et
        //    supprime ceux qui n'existaient pas encore (ils restent dans le snapshot "avant").
        //    `checkout-index` réécrit ensuite tous les fichiers, pour être sûr du résultat.
        self.run(&["read-tree", &current_tree])?;
        self.run(&["read-tree", "--reset", "-u", &snapshot.worktree_tree])?;
        self.run(&["checkout-index", "-a", "-f", "-q"])?;

        // 4. Index : on remet ce qui était prêt à être commité, sans toucher aux fichiers.
        self.run(&["read-tree", &snapshot.index_tree])?;
        Ok(())
    }

    /// Calcule ce que changerait un retour à ce snapshot, sans rien modifier.
    pub fn preview_restore(&self, snapshot: &Snapshot) -> Result<RestorePreview, GitError> {
        let current_tree = self.worktree_tree()?;
        let changes = self.diff_trees(&current_tree, &snapshot.worktree_tree)?;

        let current_index = self.run(&["write-tree"])?.trim().to_string();
        let staging = self
            .diff_trees(&current_index, &snapshot.index_tree)?
            .into_iter()
            .map(|(_, path)| path)
            .collect();

        let current_head = self.head_commit();
        let commit = if current_head == snapshot.head {
            None
        } else {
            Some((
                self.describe_commit(&current_head),
                self.describe_commit(&snapshot.head),
            ))
        };

        let current_branch = self.head_ref();
        let branch = (current_branch != snapshot.head_ref).then(|| {
            (
                branch_name(&current_branch),
                branch_name(&snapshot.head_ref),
            )
        });

        Ok(RestorePreview {
            branch,
            commit,
            changes,
            staging,
        })
    }

    /// Liste les fichiers qui diffèrent entre deux arbres Git.
    pub(crate) fn diff_trees(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<(Change, String)>, GitError> {
        let output = self.run(&[
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--name-status",
            from,
            to,
        ])?;

        // Format : "M\0chemin\0A\0chemin\0..." → on lit les champs deux par deux.
        let mut changes = Vec::new();
        let mut fields = output.split('\0').filter(|f| !f.is_empty());
        while let (Some(code), Some(path)) = (fields.next(), fields.next()) {
            let change = match code {
                "A" => Change::Added,
                "D" => Change::Deleted,
                _ => Change::Modified,
            };
            changes.push((change, path.to_string()));
        }
        Ok(changes)
    }

    /// « a1b2c3d Message du commit », ou « aucun commit ».
    fn describe_commit(&self, commit: &Option<String>) -> String {
        match commit {
            Some(oid) => self
                .run(&["log", "-1", "--format=%h %s", oid, "--"])
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| oid[..oid.len().min(7)].to_string()),
            None => "aucun commit".to_string(),
        }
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
            ("BISECT_LOG", "un git bisect"),
        ];
        for (file, name) in operations {
            if self.git_path(file)?.exists() {
                return Err(GitError::Refused(format!(
                    "Impossible pendant {name} en cours : termine-le ou annule-le d'abord."
                )));
            }
        }
        // Pendant la recherche du commit fautif, le dossier montre une ancienne version.
        if self.git_path("rewind/bisect")?.exists() {
            return Err(GitError::Refused(
                "Une recherche du commit fautif est en cours : termine-la ou abandonne-la.".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn head_commit(&self) -> Option<String> {
        self.run(&["rev-parse", "-q", "--verify", "HEAD^{commit}"])
            .ok()
            .map(|s| s.trim().to_string())
    }

    pub(crate) fn head_ref(&self) -> Option<String> {
        self.run(&["symbolic-ref", "-q", "HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// Construit l'arbre du dossier de travail complet.
    ///
    /// Astuce : on travaille sur une **copie temporaire de l'index**
    /// (variable `GIT_INDEX_FILE`), donc le vrai index n'est jamais modifié.
    pub(crate) fn worktree_tree(&self) -> Result<String, GitError> {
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

    pub(crate) fn commit_tree(
        &self,
        tree: &str,
        parents: &[&str],
        message: &str,
    ) -> Result<String, GitError> {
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

/// Ce que changerait un retour en arrière : affiché avant de confirmer.
#[derive(Debug, Clone, PartialEq)]
pub struct RestorePreview {
    /// Changement de branche : (actuelle, après restauration).
    pub branch: Option<(String, String)>,
    /// Changement de commit : (actuel, après restauration).
    pub commit: Option<(String, String)>,
    /// Fichiers touchés, vus depuis l'état actuel :
    /// `Added` = sera recréé, `Deleted` = sera supprimé, `Modified` = sera modifié.
    pub changes: Vec<(Change, String)>,
    /// Fichiers dont l'état « prêt à commit » changera.
    pub staging: Vec<String>,
}

impl RestorePreview {
    /// Vrai si revenir à ce point ne changerait rien.
    pub fn is_empty(&self) -> bool {
        self.branch.is_none()
            && self.commit.is_none()
            && self.changes.is_empty()
            && self.staging.is_empty()
    }
}

fn branch_name(head_ref: &Option<String>) -> String {
    match head_ref {
        Some(r) => r.strip_prefix("refs/heads/").unwrap_or(r).to_string(),
        None => "HEAD détachée".to_string(),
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
