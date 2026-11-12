//! V1.5 — Le stockage hors du dépôt.
//!
//! Les ombres (`shadow.rs`) vivent dans le dossier `.git` du projet : si l'on
//! supprime le dossier, ou qu'on reclone le projet, elles disparaissent avec lui.
//! rewind en garde donc une **copie ailleurs** :
//!
//! ```text
//! %APPDATA%\rewind\sauvegardes\<projet>-<empreinte>\   ← un dépôt Git « nu »
//!     refs/rewind/shadow/main    ← la dernière sauvegarde de chaque branche
//! ```
//!
//! - **Copier** : après chaque sauvegarde automatique, un `git fetch` fait par la
//!   copie ramène les ombres du projet. Git n'envoie que ce qui est nouveau.
//! - **Reconnaître le projet** : par l'adresse de son dépôt distant (`origin`), la
//!   même pour un nouveau clone ; sans distant, par le chemin du dossier.
//! - **Récupérer** : dans un dépôt recloné, les sauvegardes de la copie qu'il ne
//!   contient pas sont importées dans la corbeille, comme ombres « gardées ».
//!
//! La copie peut contenir des secrets (comme les ombres) : elle reste sur
//! l'ordinateur, dans le dossier de l'utilisateur.

use std::fs;
use std::path::{Path, PathBuf};

use crate::git::{execute, hidden_command, GitError, Repo};
use crate::recent::RecentRepos;
use crate::shadow::ShadowSave;

const SHADOW_REFS: &str = "refs/rewind/shadow/";

/// Une sauvegarde présente dans la copie hors du dépôt.
#[derive(Debug, Clone, PartialEq)]
pub struct BackupEntry {
    pub branch: String,
    pub commit: String,
    /// Date de la sauvegarde (secondes Unix).
    pub timestamp: u64,
}

/// Le dossier des copies : `<dossier de configuration de rewind>/sauvegardes`.
pub fn default_backup_dir() -> Option<PathBuf> {
    RecentRepos::default_dir().map(|dir| dir.join("sauvegardes"))
}

impl Repo {
    /// Un tour de protection : sauvegarde le travail dans l'ombre s'il a changé,
    /// range la corbeille, puis (si `backup` est donné) copie les ombres hors du
    /// dépôt. C'est ce que font le HUD, l'application et `rewind watch`.
    pub fn protect(&self, now: u64, backup: Option<&Path>) -> Result<Option<ShadowSave>, GitError> {
        // La corbeille est rangée même si la sauvegarde échoue : les deux sont
        // indépendantes. `?` ensuite remonte la première erreur rencontrée.
        let saved = self.autosave();
        let swept = self.sweep_shadows(now);
        let saved = saved?;
        swept?;
        if let (Some(_), Some(base)) = (&saved, backup) {
            self.backup_shadows(base)?;
        }
        Ok(saved)
    }

    /// Le dossier de la copie de ce projet dans `base`.
    pub fn backup_dir(&self, base: &Path) -> PathBuf {
        // Le nom du projet, pour qu'on s'y retrouve en ouvrant le dossier, puis une
        // empreinte de son identité, pour que deux projets homonymes ne se mélangent pas.
        // Les deux viennent de l'identité, pas du nom du dossier : un clone rangé
        // dans un dossier nommé autrement doit retrouver la même copie.
        let identity = self.identity();
        let last = identity
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\', ':'])
            .next()
            .unwrap_or("projet");
        let name: String = last
            .trim_end_matches(".git")
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        base.join(format!("{name}-{:016x}", fnv1a(&identity)))
    }

    /// Copie les ombres de toutes les branches dans la copie hors du dépôt.
    pub fn backup_shadows(&self, base: &Path) -> Result<(), GitError> {
        let dir = self.backup_dir(base);
        if !dir.exists() {
            fs::create_dir_all(&dir)?;
            git_in(&dir, &["init", "-q", "--bare"])?;
            // Pour un humain qui ouvrirait le dossier : de quel projet s'agit-il ?
            fs::write(dir.join("rewind-projet.txt"), self.identity())?;
        }
        let root = self.root().to_string_lossy().into_owned();
        // `+` : la copie suit toujours la dernière sauvegarde de chaque branche.
        // (C'est la copie qui est mise à jour, jamais un dépôt partagé.)
        git_in(
            &dir,
            &[
                "fetch",
                "-q",
                &root,
                "+refs/rewind/shadow/*:refs/rewind/shadow/*",
            ],
        )?;
        Ok(())
    }

    /// Les sauvegardes de la copie que ce dépôt ne contient pas : il a été
    /// recloné, ou recréé après une suppression.
    pub fn missing_backups(&self, base: &Path) -> Result<Vec<BackupEntry>, GitError> {
        let dir = self.backup_dir(base);
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let output = git_in(
            &dir,
            &[
                "for-each-ref",
                "--format=%(refname)%00%(objectname)%00%(committerdate:unix)",
                SHADOW_REFS.trim_end_matches('/'),
            ],
        )?;
        let mut missing = Vec::new();
        for line in output.lines() {
            let mut fields = line.split('\0');
            let (Some(reference), Some(commit), Some(date)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Some(branch) = reference.strip_prefix(SHADOW_REFS) else {
                continue;
            };
            // `cat-file -e` réussit si le commit existe déjà ici : rien à récupérer.
            if self.run(&["cat-file", "-e", commit]).is_ok() {
                continue;
            }
            missing.push(BackupEntry {
                branch: branch.to_string(),
                commit: commit.to_string(),
                timestamp: date.parse().unwrap_or_default(),
            });
        }
        Ok(missing)
    }

    /// Importe les sauvegardes manquantes dans la corbeille, comme ombres gardées
    /// (`refs/rewind/kept/<branche>/<date>`) : elles ne s'effacent pas seules.
    pub fn import_backups(&self, base: &Path, now: u64) -> Result<String, GitError> {
        let missing = self.missing_backups(base)?;
        if missing.is_empty() {
            return Ok("Aucune sauvegarde à récupérer.".to_string());
        }
        let dir = self.backup_dir(base).to_string_lossy().into_owned();
        for entry in &missing {
            let refspec = format!(
                "{SHADOW_REFS}{}:refs/rewind/kept/{}/{now}",
                entry.branch, entry.branch
            );
            self.run(&["fetch", "-q", &dir, &refspec])?;
        }
        Ok(format!(
            "{} sauvegarde(s) récupérée(s) hors du dépôt : elles sont dans la corbeille.",
            missing.len()
        ))
    }

    /// Ce qui identifie le projet : l'adresse de son distant, sinon son chemin.
    fn identity(&self) -> String {
        self.run(&["remote", "get-url", "origin"])
            .map(|url| url.trim().to_string())
            .ok()
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| self.root().to_string_lossy().into_owned())
    }
}

/// Une commande Git dans la copie (un dépôt nu : pas de dossier de travail).
fn git_in(dir: &Path, args: &[&str]) -> Result<String, GitError> {
    let mut cmd = hidden_command("git");
    cmd.arg("--git-dir").arg(dir).args(args);
    execute(cmd, args)
}

/// Empreinte FNV-1a sur 64 bits.
///
/// Pourquoi pas le `DefaultHasher` de Rust ? Son résultat peut changer d'une version
/// de Rust à l'autre : le même projet changerait de dossier de copie. FNV-1a est
/// minuscule, fixe et suffisant ici (ce n'est pas de la cryptographie).
fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        // `wrapping_mul` : on veut que le calcul « fasse le tour » au-delà de 64 bits,
        // sans l'erreur de dépassement que Rust signalerait en mode debug.
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_empreinte_ne_change_pas_d_une_fois_sur_l_autre() {
        // Valeurs de référence de FNV-1a 64 bits.
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
    }
}
