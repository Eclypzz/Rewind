//! Les branches : la carte des fonctionnalités du projet.
//!
//! ## La filiation
//!
//! Git ne sait pas qu'une branche est « née » d'une autre : pour lui, une branche
//! n'est qu'une étiquette posée sur un commit. rewind ajoute cette mémoire :
//! 1. quand il crée une branche, il note son parent dans la configuration du dépôt
//!    (`branch.<nom>.rewindParent`, que Git déplace tout seul lors d'un renommage) ;
//! 2. pour une branche créée ailleurs, il lit la trace « Created from X » que Git
//!    laisse dans l'historique local de la branche (le reflog) ;
//! 3. sinon, la branche est rattachée à la racine du projet (`main` ou `master`).

use std::collections::HashSet;

use crate::git::{execute, GitError, Repo};
use crate::lifecycle::ArchivedBranch;

/// Une branche locale, avec ce qu'il faut pour l'afficher dans l'arbre.
#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    pub name: String,
    /// Branche dont elle est issue, `None` pour la racine du projet.
    pub parent: Option<String>,
    /// Vrai si c'est la branche actuelle.
    pub is_current: bool,
    /// Hash court du dernier commit.
    pub commit: String,
    /// Titre du dernier commit.
    pub subject: String,
    /// Date du dernier commit (secondes Unix).
    pub timestamp: u64,
    /// Branche distante suivie, par exemple `origin/f1`.
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Branche dans laquelle tout son travail se trouve déjà (sa branche parente),
    /// `None` si elle a du travail que son parent n'a pas.
    pub merged_into: Option<String>,
}

/// Une version d'une branche, c'est-à-dire un de ses commits.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    /// Numéro dans la branche : 1 pour son premier commit.
    pub number: usize,
    pub commit: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    /// Date du commit (secondes Unix).
    pub timestamp: u64,
}

/// Une ligne de l'arbre des branches, dans l'ordre d'affichage.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchNode {
    /// Profondeur : 0 pour la racine, 1 pour ses enfants, etc.
    pub depth: usize,
    pub branch: Branch,
    /// Vrai si c'est le dernier enfant de son parent (dessin `└─` au lieu de `├─`).
    pub is_last: bool,
    /// Pour chaque ancêtre (hors racine), vrai s'il était le dernier de ses frères :
    /// sert à savoir où dessiner les traits verticaux `│`.
    pub ancestors_last: Vec<bool>,
    /// `Some` pour une branche supprimée qui reste sur la carte (« fantôme »).
    pub archived: Option<ArchivedBranch>,
}

impl Repo {
    /// Toutes les branches locales, triées par nom.
    pub fn branches(&self) -> Result<Vec<Branch>, GitError> {
        // `%00` : Git insère un caractère nul entre les champs, qui ne peut pas
        // apparaître dans un nom de branche ni dans un titre de commit.
        let format = [
            "%(refname:short)",
            "%(HEAD)",
            "%(objectname:short)",
            "%(committerdate:unix)",
            "%(upstream:short)",
            "%(upstream:track,nobracket)",
            "%(contents:subject)",
        ]
        .join("%00");
        let output = self.run(&["for-each-ref", &format!("--format={format}"), "refs/heads"])?;

        let mut branches: Vec<Branch> = output.lines().filter_map(parse_branch_line).collect();

        let names: Vec<String> = branches.iter().map(|b| b.name.clone()).collect();
        let root = root_branch(&names);
        // Toutes les filiations notées sont lues en un seul appel à Git :
        // l'arbre est rafraîchi souvent, chaque appel compte.
        let noted = self.rewind_parents()?;
        for branch in &mut branches {
            branch.parent = self.parent_of(&branch.name, &names, root.as_deref(), &noted);
        }

        // Fusionnée : tout son travail est déjà dans son parent. Cas particulier :
        // si elle pointe sur le même commit que lui, c'est soit une branche qu'on
        // vient de créer (pas fusionnée), soit une fusion en avance rapide. On les
        // distingue par son reflog : a-t-elle déjà reçu un commit ?
        let tips: Vec<(String, String)> = branches
            .iter()
            .map(|b| (b.name.clone(), b.commit.clone()))
            .collect();
        for branch in &mut branches {
            let Some(parent) = &branch.parent else {
                continue;
            };
            let parent_tip = tips.iter().find(|(n, _)| n == parent).map(|(_, c)| c);
            let had_own_work = parent_tip != Some(&branch.commit)
                || self
                    .run(&[
                        "reflog",
                        "show",
                        "--format=%gs",
                        &format!("refs/heads/{}", branch.name),
                        "--",
                    ])
                    .is_ok_and(|log| log.lines().any(|l| l.starts_with("commit")));
            if had_own_work
                && self
                    .run(&[
                        "merge-base",
                        "--is-ancestor",
                        &format!("refs/heads/{}", branch.name),
                        &format!("refs/heads/{parent}"),
                    ])
                    .is_ok()
            {
                branch.merged_into = Some(parent.clone());
            }
        }
        Ok(branches)
    }

    /// Les branches dans l'ordre de l'arbre : chaque parent suivi de ses enfants.
    /// Les branches dans l'ordre de l'arbre : chaque parent suivi de ses enfants,
    /// y compris les branches supprimées qui restent sur la carte (fantômes).
    pub fn branch_tree(&self) -> Result<Vec<BranchNode>, GitError> {
        let mut branches = self.branches()?;
        let ghosts = self.archived_branches()?;

        // Un fantôme garde son parent s'il existe encore (vivant ou fantôme),
        // sinon il est rattaché à la racine du projet.
        let live_names: Vec<String> = branches.iter().map(|b| b.name.clone()).collect();
        let root = root_branch(&live_names);
        let known = |name: &str| {
            live_names.iter().any(|n| n == name) || ghosts.iter().any(|g| g.name == name)
        };
        for ghost in &ghosts {
            branches.push(Branch {
                name: ghost.name.clone(),
                parent: ghost
                    .parent
                    .clone()
                    .filter(|p| known(p))
                    .or_else(|| root.clone()),
                is_current: false,
                commit: ghost.commit[..7.min(ghost.commit.len())].to_string(),
                subject: ghost.subject.clone(),
                timestamp: ghost.deleted_at,
                upstream: None,
                ahead: 0,
                behind: 0,
                merged_into: None,
            });
        }
        branches.sort_by(|a, b| a.name.cmp(&b.name));

        let input = TreeInput {
            all: &branches,
            ghosts: &ghosts,
        };
        let mut nodes = Vec::new();
        let mut visited = HashSet::new();
        let roots: Vec<&Branch> = branches.iter().filter(|b| b.parent.is_none()).collect();
        for root in &roots {
            add_subtree(root, &input, 0, true, &[], &mut visited, &mut nodes);
        }
        // Sécurité : une filiation en boucle (a → b → a) laisserait des branches
        // inaccessibles depuis la racine. On les affiche quand même, au premier niveau.
        for branch in &branches {
            if !visited.contains(&branch.name) {
                add_subtree(branch, &input, 0, true, &[], &mut visited, &mut nodes);
            }
        }
        Ok(nodes)
    }

    /// Les versions d'une branche : ses commits propres, depuis qu'elle est partie de
    /// son parent (tous les commits pour la racine), du plus ancien au plus récent.
    /// Seules les `limit` plus récentes sont renvoyées, avec leur vrai numéro.
    pub fn branch_versions(&self, name: &str, limit: usize) -> Result<Vec<Version>, GitError> {
        self.check_branch_name(name)?;
        let parent = self
            .branches()?
            .into_iter()
            .find(|b| b.name == name)
            .ok_or_else(|| GitError::Refused(format!("La branche {name} est introuvable.")))?
            .parent;
        // `parent..branche` : les commits de la branche qui ne sont pas dans le parent.
        let range = match &parent {
            Some(parent) => format!("refs/heads/{parent}..refs/heads/{name}"),
            None => format!("refs/heads/{name}"),
        };

        let total: usize = self
            .run(&["rev-list", "--count", &range, "--"])?
            .trim()
            .parse()
            .map_err(|_| GitError::Parse("nombre de commits illisible".into()))?;
        let output = self.run(&[
            "log",
            &format!("-n{limit}"),
            "--format=%H%x00%h%x00%ct%x00%an%x00%s",
            &range,
            "--",
        ])?;

        // `git log` donne les plus récents d'abord : le premier porte le numéro `total`.
        let mut versions: Vec<Version> = output
            .lines()
            .enumerate()
            .filter_map(|(i, line)| parse_version_line(line, total - i))
            .collect();
        versions.reverse();
        Ok(versions)
    }

    /// Crée une branche à partir d'une autre branche (ou d'un commit), sans s'y placer.
    pub fn create_branch(&self, name: &str, from: &str) -> Result<String, GitError> {
        self.check_branch_name(name)?;
        if self.local_branch_exists(name) {
            return Err(GitError::Refused(format!("La branche {name} existe déjà.")));
        }
        let from_commit = format!("{from}^{{commit}}");
        if from.starts_with('-')
            || self
                .run(&["rev-parse", "-q", "--verify", &from_commit])
                .is_err()
        {
            return Err(GitError::Refused(format!("« {from} » est introuvable.")));
        }
        let from_is_branch = self.local_branch_exists(from);

        self.perform(format!("Créer la branche {name} depuis {from}"), |repo| {
            repo.run(&["branch", name, from])?;
            if from_is_branch {
                repo.run(&["config", &format!("branch.{name}.rewindParent"), from])?;
            }
            Ok(())
        })
    }

    /// Se place sur une autre branche. Le travail en cours suit, sauf si la branche
    /// visée modifie les mêmes fichiers : Git refuse alors, et rien n'est perdu.
    pub fn switch_branch(&self, name: &str) -> Result<String, GitError> {
        self.check_branch_name(name)?;
        if !self.local_branch_exists(name) {
            return Err(GitError::Refused(format!(
                "La branche {name} est introuvable."
            )));
        }
        if self.current_branch().as_deref() == Some(name) {
            return Err(GitError::Refused(format!(
                "Tu es déjà sur la branche {name}."
            )));
        }

        self.perform(format!("Aller sur la branche {name}"), |repo| {
            let args = ["switch", "-q", name];
            let mut cmd = repo.command(&args);
            // Messages de Git en anglais, pour reconnaître le cas à coup sûr.
            cmd.env("LC_ALL", "C");
            match execute(cmd, &args) {
                Ok(_) => Ok(()),
                Err(GitError::CommandFailed { stderr, .. })
                    if stderr.contains("would be overwritten") =>
                {
                    Err(GitError::Refused(format!(
                        "Ton travail en cours serait écrasé par la branche {name}. \
                         Fais un commit de tes modifications, ou annule-les, avant de changer."
                    )))
                }
                Err(other) => Err(other),
            }
        })
    }

    /// Renomme une branche ; ses enfants dans l'arbre suivent le nouveau nom.
    pub fn rename_branch(&self, old: &str, new: &str) -> Result<String, GitError> {
        self.check_branch_name(old)?;
        self.check_branch_name(new)?;
        if !self.local_branch_exists(old) {
            return Err(GitError::Refused(format!(
                "La branche {old} est introuvable."
            )));
        }
        if self.local_branch_exists(new) {
            return Err(GitError::Refused(format!("La branche {new} existe déjà.")));
        }

        self.perform(format!("Renommer la branche {old} en {new}"), |repo| {
            // Git déplace aussi la configuration de la branche, donc son propre parent.
            repo.run(&["branch", "-m", old, new])?;
            for (child, parent) in repo.rewind_parents()? {
                if parent == old {
                    repo.run(&["config", &format!("branch.{child}.rewindParent"), new])?;
                }
            }
            Ok(())
        })
    }

    /// Filiations notées par rewind : (branche, parent).
    pub(crate) fn rewind_parents(&self) -> Result<Vec<(String, String)>, GitError> {
        // Git renvoie une erreur quand aucune clé ne correspond : liste vide.
        let output = self
            .run(&["config", "--get-regexp", r"^branch\..*\.rewindparent$"])
            .unwrap_or_default();
        Ok(output
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter_map(|(key, parent)| {
                let branch = key.strip_prefix("branch.")?.strip_suffix(".rewindparent")?;
                Some((branch.to_string(), parent.trim().to_string()))
            })
            .collect())
    }

    /// Remplace toutes les filiations notées par celles données (utilisé par `restore`).
    pub(crate) fn set_rewind_parents(&self, parents: &[(String, String)]) -> Result<(), GitError> {
        for (branch, _) in self.rewind_parents()? {
            self.run(&[
                "config",
                "--unset",
                &format!("branch.{branch}.rewindParent"),
            ])?;
        }
        for (branch, parent) in parents {
            self.run(&["config", &format!("branch.{branch}.rewindParent"), parent])?;
        }
        Ok(())
    }

    /// Supprime une branche locale, même si son travail n'a pas été fusionné.
    /// Sans danger : le snapshot pris avant garde son dernier commit, et `u` la restaure.
    pub fn delete_branch(&self, name: &str) -> Result<String, GitError> {
        self.check_branch_name(name)?;
        if self.current_branch().as_deref() == Some(name) {
            return Err(GitError::Refused(format!(
                "Tu es sur la branche {name} : change d'abord de branche pour la supprimer."
            )));
        }
        // La fiche qui gardera la branche sur la carte après sa suppression.
        let record = self.archive_record(name)?;
        let description = self.perform(format!("Supprimer la branche {name}"), |repo| {
            repo.run(&["branch", "-D", name]).map(drop)
        })?;
        self.archive(record)?;
        Ok(description)
    }

    /// Nom de la branche actuelle, `None` si HEAD est détachée.
    pub fn current_branch(&self) -> Option<String> {
        self.run(&["symbolic-ref", "-q", "--short", "HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
    }

    fn local_branch_exists(&self, name: &str) -> bool {
        self.run(&["rev-parse", "-q", "--verify", &format!("refs/heads/{name}")])
            .is_ok()
    }

    /// Trouve le parent d'une branche (voir l'explication en haut du fichier).
    fn parent_of(
        &self,
        name: &str,
        existing: &[String],
        root: Option<&str>,
        noted: &[(String, String)],
    ) -> Option<String> {
        if Some(name) == root {
            return None;
        }
        let is_candidate = |parent: &str| parent != name && existing.iter().any(|b| b == parent);

        // 1. Filiation notée par rewind.
        if let Some((_, parent)) = noted.iter().find(|(branch, _)| branch == name) {
            if is_candidate(parent) {
                return Some(parent.clone());
            }
        }

        // 2. Trace laissée par Git à la création : la plus ancienne entrée du reflog.
        if let Ok(reflog) = self.run(&[
            "reflog",
            "show",
            "--format=%gs",
            &format!("refs/heads/{name}"),
            "--",
        ]) {
            let created_from = reflog
                .lines()
                .last()
                .and_then(|line| line.strip_prefix("branch: Created from "));
            if let Some(parent) = created_from.map(str::trim) {
                if is_candidate(parent) {
                    return Some(parent.to_string());
                }
            }
        }

        // 3. Par défaut : rattachée à la racine du projet.
        root.map(str::to_string)
    }

    /// Vérifie qu'un nom de branche est valide pour Git.
    fn check_branch_name(&self, name: &str) -> Result<(), GitError> {
        // Un nom qui commence par « - » serait lu comme une option de commande.
        let valid = !name.is_empty()
            && !name.starts_with('-')
            && self.run(&["check-ref-format", "--branch", name]).is_ok();
        if valid {
            Ok(())
        } else {
            Err(GitError::Refused(format!(
                "« {name} » n'est pas un nom de branche valide."
            )))
        }
    }
}

/// La racine du projet : `main`, sinon `master`, sinon la première branche.
fn root_branch(names: &[String]) -> Option<String> {
    ["main", "master"]
        .iter()
        .find(|candidate| names.iter().any(|n| n == *candidate))
        .map(|n| n.to_string())
        .or_else(|| names.first().cloned())
}

/// Ce qu'il faut pour construire l'arbre : toutes les branches (vivantes et
/// fantômes), et les fiches des fantômes.
struct TreeInput<'a> {
    all: &'a [Branch],
    ghosts: &'a [ArchivedBranch],
}

/// Ajoute une branche puis, récursivement, ses enfants (triés par nom).
fn add_subtree(
    branch: &Branch,
    input: &TreeInput,
    depth: usize,
    is_last: bool,
    ancestors_last: &[bool],
    visited: &mut HashSet<String>,
    nodes: &mut Vec<BranchNode>,
) {
    if !visited.insert(branch.name.clone()) {
        return; // Déjà affichée : protège contre les boucles.
    }
    nodes.push(BranchNode {
        depth,
        branch: branch.clone(),
        is_last,
        ancestors_last: ancestors_last.to_vec(),
        archived: input.ghosts.iter().find(|g| g.name == branch.name).cloned(),
    });
    let all = input.all;

    let children: Vec<&Branch> = all
        .iter()
        .filter(|b| b.parent.as_deref() == Some(branch.name.as_str()))
        .collect();
    // La racine n'a pas de trait vertical à prolonger : on ne l'ajoute pas aux ancêtres.
    let mut next_ancestors = ancestors_last.to_vec();
    if depth > 0 {
        next_ancestors.push(is_last);
    }
    for (i, child) in children.iter().enumerate() {
        let last = i == children.len() - 1;
        add_subtree(
            child,
            input,
            depth + 1,
            last,
            &next_ancestors,
            visited,
            nodes,
        );
    }
}

/// Lit une ligne de `for-each-ref` (champs séparés par `\0`).
fn parse_branch_line(line: &str) -> Option<Branch> {
    let mut fields = line.split('\0');
    let name = fields.next()?.to_string();
    let is_current = fields.next()? == "*";
    let commit = fields.next()?.to_string();
    let timestamp = fields.next()?.parse().unwrap_or_default();
    let upstream = Some(fields.next()?.to_string()).filter(|u| !u.is_empty());
    let (ahead, behind) = parse_track(fields.next()?);
    let subject = fields.next().unwrap_or_default().to_string();
    Some(Branch {
        name,
        parent: None,
        is_current,
        commit,
        subject,
        timestamp,
        upstream,
        ahead,
        behind,
        merged_into: None,
    })
}

/// Lit une ligne de `git log` (champs séparés par `\0`).
fn parse_version_line(line: &str, number: usize) -> Option<Version> {
    let mut fields = line.split('\0');
    Some(Version {
        number,
        commit: fields.next()?.to_string(),
        short: fields.next()?.to_string(),
        timestamp: fields.next()?.parse().unwrap_or_default(),
        author: fields.next()?.to_string(),
        subject: fields.next().unwrap_or_default().to_string(),
    })
}

/// Lit « ahead 2, behind 1 » (ou « ahead 2 », « behind 1 », « gone », vide).
fn parse_track(track: &str) -> (u32, u32) {
    let mut ahead = 0;
    let mut behind = 0;
    for part in track.split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            ahead = n.parse().unwrap_or_default();
        } else if let Some(n) = part.strip_prefix("behind ") {
            behind = n.parse().unwrap_or_default();
        }
    }
    (ahead, behind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_l_avance_et_le_retard() {
        assert_eq!(parse_track("ahead 2, behind 1"), (2, 1));
        assert_eq!(parse_track("behind 3"), (0, 3));
        assert_eq!(parse_track("gone"), (0, 0));
        assert_eq!(parse_track(""), (0, 0));
    }

    #[test]
    fn choisit_la_racine_du_projet() {
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            root_branch(&names(&["dev", "main"])).as_deref(),
            Some("main")
        );
        assert_eq!(
            root_branch(&names(&["dev", "master"])).as_deref(),
            Some("master")
        );
        assert_eq!(root_branch(&names(&["dev"])).as_deref(), Some("dev"));
        assert_eq!(root_branch(&[]), None);
    }
}
