//! V2 — Trouver le commit qui a cassé quelque chose.
//!
//! ## L'idée : la recherche par dichotomie
//!
//! On connaît une version qui marchait (`good`) et la version actuelle, qui ne
//! marche plus. Entre les deux, il y a N commits ; l'un d'eux a introduit le
//! problème. Au lieu de les essayer un par un, on teste celui du **milieu** :
//! - s'il marche, le coupable est dans la moitié plus récente ;
//! - sinon, il est dans la moitié plus ancienne (ou c'est lui).
//!
//! À chaque essai, on divise le nombre de suspects par deux : 100 commits
//! demandent environ 7 essais, 1 000 environ 10.
//!
//! ```text
//! good  c0  c1  c2  c3  c4  c5  c6  c7 = HEAD (cassé)
//!       lo              mid             hi
//! ```
//! `lo..=hi` contient toujours le coupable, et `hi` est toujours « cassé ».
//!
//! ## Sécurité
//!
//! Pendant la recherche, le dossier affiche successivement les versions à tester
//! (HEAD détachée). On exige donc que tout soit commité avant de commencer, on
//! bloque les autres actions pendant la recherche, et on revient toujours au
//! point de départ à la fin ou en cas d'abandon. L'état de la recherche est
//! enregistré dans `.git/rewind/bisect` : il survit à une fermeture de rewind.

use std::fs;
use std::process::{Command, Stdio};

use crate::branches::Version;
use crate::git::{GitError, Repo};
use crate::status::Change;

/// Une recherche en cours.
#[derive(Debug, Clone, PartialEq)]
pub struct BisectSession {
    /// Branche de départ (`None` si HEAD était détachée).
    pub branch: Option<String>,
    /// Commit de départ.
    pub head: String,
    /// Dernière version connue qui marchait.
    pub good: String,
    /// Les suspects, du plus ancien au plus récent (le dernier est HEAD).
    pub candidates: Vec<String>,
    /// Le coupable est entre `lo` et `hi` (inclus) ; `hi` est connu comme cassé.
    pub lo: usize,
    pub hi: usize,
}

impl BisectSession {
    /// Indice de la prochaine version à tester : le milieu de l'intervalle.
    fn middle(&self) -> usize {
        (self.lo + self.hi) / 2
    }

    /// Nombre de suspects restants.
    pub fn remaining(&self) -> usize {
        self.hi - self.lo + 1
    }

    /// Nombre d'essais restants, au plus : log₂ du nombre de suspects, arrondi au-dessus.
    pub fn steps_left(&self) -> usize {
        let n = self.remaining();
        // Nombre de bits nécessaires pour écrire n - 1 : c'est ⌈log₂ n⌉.
        (usize::BITS - (n - 1).leading_zeros()) as usize
    }
}

/// Où en est la recherche.
#[derive(Debug, Clone, PartialEq)]
pub enum BisectStep {
    /// Le dossier montre `commit` : est-ce que ça marche ?
    Testing {
        commit: Version,
        /// Suspects restants.
        remaining: usize,
        /// Essais restants, au plus.
        steps_left: usize,
    },
    /// Le coupable est trouvé ; on est revenu au point de départ.
    Found(BisectCulprit),
}

/// Le commit qui a introduit le problème.
#[derive(Debug, Clone, PartialEq)]
pub struct BisectCulprit {
    pub commit: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    /// Date du commit (secondes Unix).
    pub timestamp: u64,
    /// Fichiers modifiés par ce commit.
    pub files: Vec<(Change, String)>,
}

impl Repo {
    /// Lance la recherche : `good` est une version qui marchait, la version
    /// actuelle ne marche plus. Le dossier montre la première version à tester.
    pub fn bisect_start(&self, good: &str) -> Result<BisectStep, GitError> {
        if self.bisect_session()?.is_some() {
            return Err(GitError::Refused(
                "Une recherche est déjà en cours : termine-la ou abandonne-la.".into(),
            ));
        }
        self.ensure_no_operation_in_progress()?;

        let status = self.status()?;
        if status.staged().count() + status.unstaged().count() + status.conflicts().count() > 0 {
            return Err(GitError::Refused(
                "Tu as des modifications non commitées : fais un commit (ou annule-les) \
                 avant de lancer la recherche."
                    .into(),
            ));
        }

        let head = self
            .head_commit()
            .ok_or_else(|| GitError::Refused("Le dépôt n'a encore aucun commit.".into()))?;
        let good = self
            .run(&["rev-parse", "--verify", &format!("{good}^{{commit}}")])
            .map_err(|_| GitError::Refused(format!("La version {good} est introuvable.")))?
            .trim()
            .to_string();
        if self
            .run(&["merge-base", "--is-ancestor", &good, &head])
            .is_err()
        {
            return Err(GitError::Refused(format!(
                "{} n'est pas un ancêtre de la version actuelle : choisis une version \
                 plus ancienne de cette branche.",
                &good[..7.min(good.len())]
            )));
        }

        // Les suspects : les commits de la branche après `good`, du plus ancien au plus récent.
        let candidates: Vec<String> = self
            .run(&[
                "rev-list",
                "--first-parent",
                "--reverse",
                &format!("{good}..{head}"),
                "--",
            ])?
            .lines()
            .map(str::to_string)
            .collect();
        if candidates.is_empty() {
            return Err(GitError::Refused(
                "Cette version est la version actuelle : choisis une version plus ancienne.".into(),
            ));
        }

        let session = BisectSession {
            branch: self.current_branch(),
            head,
            good,
            lo: 0,
            hi: candidates.len() - 1,
            candidates,
        };
        self.next_step(session)
    }

    /// Répond à « ça marche ? » pour la version affichée.
    pub fn bisect_mark(&self, works: bool) -> Result<BisectStep, GitError> {
        let mut session = self.bisect_session()?.ok_or_else(|| {
            GitError::Refused("Aucune recherche du commit fautif en cours.".into())
        })?;
        let middle = session.middle();
        if works {
            session.lo = middle + 1; // Le coupable est plus récent.
        } else {
            session.hi = middle; // Le coupable est celui-ci ou plus ancien.
        }
        self.next_step(session)
    }

    /// Mode automatique : lance `command` sur chaque version à tester.
    /// La commande réussit (code 0) = ça marche ; elle échoue = c'est cassé.
    pub fn bisect_run(&self, command: &str) -> Result<BisectStep, GitError> {
        loop {
            if self.bisect_session()?.is_none() {
                return Err(GitError::Refused(
                    "Aucune recherche du commit fautif en cours.".into(),
                ));
            }
            let works = self.run_check(command)?;
            if let found @ BisectStep::Found(_) = self.bisect_mark(works)? {
                return Ok(found);
            }
        }
    }

    /// Abandonne la recherche et revient au point de départ.
    pub fn bisect_abort(&self) -> Result<(), GitError> {
        match self.bisect_session()? {
            Some(session) => self.go_home(&session),
            None => Ok(()),
        }
    }

    /// Les versions précédentes de la branche actuelle, de la plus récente à la plus
    /// ancienne (sans la version actuelle) : parmi elles, celle qui marchait.
    pub fn previous_versions(&self, limit: usize) -> Result<Vec<Version>, GitError> {
        let output = match self.run(&[
            "log",
            "--first-parent",
            "--skip=1",
            &format!("-n{limit}"),
            "--format=%H",
            "HEAD",
            "--",
        ]) {
            Ok(output) => output,
            Err(_) => return Ok(Vec::new()), // Aucun commit.
        };
        output
            .lines()
            .enumerate()
            .map(|(i, commit)| self.describe_version(commit, i + 1))
            .collect()
    }

    /// L'étape en cours d'une recherche déjà lancée (par exemple après avoir
    /// fermé puis rouvert rewind), sans rien changer.
    pub fn bisect_current(&self) -> Result<Option<BisectStep>, GitError> {
        let Some(session) = self.bisect_session()? else {
            return Ok(None);
        };
        let middle = session.middle();
        Ok(Some(BisectStep::Testing {
            commit: self.describe_version(&session.candidates[middle], middle + 1)?,
            remaining: session.remaining(),
            steps_left: session.steps_left(),
        }))
    }

    /// La recherche en cours, s'il y en a une.
    pub fn bisect_session(&self) -> Result<Option<BisectSession>, GitError> {
        let path = self.git_path("rewind/bisect")?;
        if !path.exists() {
            return Ok(None);
        }
        let content = fs::read_to_string(path)?;
        let field = |key: &str| {
            content
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .map(|v| v.trim().to_string())
                .ok_or_else(|| GitError::Parse(format!("recherche sans champ « {key} »")))
        };
        let number = |key: &str| -> Result<usize, GitError> {
            field(key)?
                .parse()
                .map_err(|_| GitError::Parse(format!("champ « {key} » illisible")))
        };
        let branch = field("branch: ")?;
        Ok(Some(BisectSession {
            branch: (branch != "detached").then_some(branch),
            head: field("head: ")?,
            good: field("good: ")?,
            lo: number("lo: ")?,
            hi: number("hi: ")?,
            candidates: field("candidates: ")?
                .split_whitespace()
                .map(str::to_string)
                .collect(),
        }))
    }

    /// Montre la prochaine version à tester, ou conclut si le coupable est trouvé.
    fn next_step(&self, session: BisectSession) -> Result<BisectStep, GitError> {
        if session.lo >= session.hi {
            let culprit = self.describe_culprit(&session.candidates[session.hi])?;
            self.go_home(&session)?;
            return Ok(BisectStep::Found(culprit));
        }

        let middle = session.middle();
        let commit = &session.candidates[middle];
        let args = ["switch", "-q", "--detach", commit];
        let mut cmd = self.command(&args);
        cmd.env("LC_ALL", "C");
        if let Err(error) = crate::git::execute(cmd, &args) {
            return Err(match error {
                GitError::CommandFailed { stderr, .. }
                    if stderr.contains("would be overwritten") =>
                {
                    GitError::Refused(
                        "Un fichier non suivi serait écrasé par une version à tester : \
                         déplace-le ou commite-le, puis relance."
                            .into(),
                    )
                }
                other => other,
            });
        }
        self.save_session(&session)?;

        Ok(BisectStep::Testing {
            commit: self.describe_version(commit, middle + 1)?,
            remaining: session.remaining(),
            steps_left: session.steps_left(),
        })
    }

    /// Revient au point de départ et efface l'état de la recherche.
    fn go_home(&self, session: &BisectSession) -> Result<(), GitError> {
        match &session.branch {
            Some(branch) => self.run(&["switch", "-q", branch])?,
            None => self.run(&["switch", "-q", "--detach", &session.head])?,
        };
        let path = self.git_path("rewind/bisect")?;
        let _ = fs::remove_file(path);
        Ok(())
    }

    fn save_session(&self, session: &BisectSession) -> Result<(), GitError> {
        let path = self.git_path("rewind/bisect")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let content = format!(
            "branch: {}\nhead: {}\ngood: {}\nlo: {}\nhi: {}\ncandidates: {}\n",
            session.branch.as_deref().unwrap_or("detached"),
            session.head,
            session.good,
            session.lo,
            session.hi,
            session.candidates.join(" ")
        );
        fs::write(path, content)?;
        Ok(())
    }

    /// Lance la commande de test dans le dossier du dépôt ; vrai si elle réussit.
    fn run_check(&self, command: &str) -> Result<bool, GitError> {
        let mut shell = shell_command(command);
        // Sa sortie est masquée : elle abîmerait l'affichage du HUD.
        let status = shell
            .current_dir(self.root())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| GitError::Refused(format!("Impossible de lancer « {command} » : {e}")))?;
        Ok(status.success())
    }

    fn describe_version(&self, commit: &str, number: usize) -> Result<Version, GitError> {
        let output = self.run(&[
            "log",
            "-1",
            "--format=%H%x00%h%x00%ct%x00%an%x00%s",
            commit,
            "--",
        ])?;
        let mut fields = output.trim_end().split('\0');
        let mut next = || fields.next().unwrap_or_default().to_string();
        Ok(Version {
            number,
            commit: next(),
            short: next(),
            timestamp: next().parse().unwrap_or_default(),
            author: next(),
            subject: next(),
        })
    }

    fn describe_culprit(&self, commit: &str) -> Result<BisectCulprit, GitError> {
        let version = self.describe_version(commit, 0)?;
        let output = self.run(&[
            "diff-tree",
            "--no-commit-id",
            "-r",
            "-z",
            "--name-status",
            "--root",
            commit,
        ])?;
        let mut files = Vec::new();
        let mut fields = output.split('\0').filter(|f| !f.is_empty());
        while let (Some(code), Some(path)) = (fields.next(), fields.next()) {
            let change = match code {
                "A" => Change::Added,
                "D" => Change::Deleted,
                _ => Change::Modified,
            };
            files.push((change, path.to_string()));
        }
        Ok(BisectCulprit {
            commit: version.commit,
            short: version.short,
            subject: version.subject,
            author: version.author,
            timestamp: version.timestamp,
            files,
        })
    }
}

/// Prépare une commande tapée par l'utilisateur, à lancer par le shell du système.
///
/// `#[cfg(windows)]` : ce code n'est compilé que sous Windows. Là, Rust protège
/// normalement les guillemets d'un argument avec `\"`, ce que `cmd.exe` ne comprend
/// pas : `raw_arg` lui transmet la commande telle quelle.
#[cfg(windows)]
fn shell_command(command: &str) -> Command {
    use std::os::windows::process::CommandExt;
    // Sans fenêtre de console, comme les appels à Git (voir `hidden_command`).
    let mut cmd = crate::git::hidden_command("cmd");
    cmd.arg("/C").raw_arg(command);
    cmd
}

#[cfg(not(windows))]
fn shell_command(command: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", command]);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(lo: usize, hi: usize) -> BisectSession {
        BisectSession {
            branch: None,
            head: String::new(),
            good: String::new(),
            candidates: Vec::new(),
            lo,
            hi,
        }
    }

    #[test]
    fn estime_le_nombre_d_essais() {
        assert_eq!(session(0, 0).steps_left(), 0, "un seul suspect : c'est lui");
        assert_eq!(session(0, 1).steps_left(), 1);
        assert_eq!(session(0, 13).steps_left(), 4, "14 suspects");
        assert_eq!(session(0, 99).steps_left(), 7, "100 suspects");
    }
}
