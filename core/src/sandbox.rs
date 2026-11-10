//! Le bac à sable : un faux projet (une petite boutique en ligne) créé pour
//! essayer rewind sans aucun risque pour ses vrais projets.
//!
//! Il contient une situation à essayer pour chaque fonctionnalité :
//! - du travail en cours (un fichier modifié, un fichier non suivi) ;
//! - une carte de branches : `connexion` → `connexion-google`, et `couleurs` ;
//! - une fusion propre (`connexion`) et une fusion en conflit (`couleurs`) ;
//! - un commit qui casse le calcul du panier, caché parmi d'autres ;
//! - un commit « perdu » par un `reset --hard`, à retrouver dans l'historique Git.
//!
//! Les commits sont datés dans le passé, pour que la chronologie ait l'air réelle.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::git::{execute, GitError};

/// Commande de test du bac à sable, pour la recherche automatique du commit
/// fautif : elle réussit tant que le calcul du panier est correct.
pub const SANDBOX_TEST_COMMAND: &str = r#"git grep -q "total = prix \* quantite" -- panier.js"#;

const DAY: u64 = 24 * 60 * 60;

/// Crée un nouveau bac à sable dans `parent` et renvoie son chemin.
pub fn create_sandbox(parent: &Path) -> Result<PathBuf, GitError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    // Un nom unique : on peut créer plusieurs bacs à sable sans conflit.
    let mut dir = parent.join("rewind-bac-a-sable");
    let mut n = 1;
    while dir.exists() {
        n += 1;
        dir = parent.join(format!("rewind-bac-a-sable-{n}"));
    }
    fs::create_dir_all(&dir)?;

    let sandbox = Sandbox { dir: dir.clone() };
    sandbox.git(&["init", "-q", "-b", "main"], None)?;
    sandbox.git(&["config", "core.autocrlf", "false"], None)?;

    // Une date dans le passé : `days` jours avant maintenant, plus quelques heures.
    let at = |days: u64, hours: u64| now - days * DAY + hours * 3600;

    sandbox.write("LISEZ-MOI.md", GUIDE)?;
    sandbox.write("index.html", "<h1>Ma boutique</h1>\n")?;
    sandbox.commit_all("Page d'accueil", at(12, 0))?;

    sandbox.write("style.css", "h1 {\n  color: black;\n}\n")?;
    sandbox.commit_all("Style de base", at(11, 2))?;

    sandbox.write(
        "panier.js",
        "// Calcul du panier\ntotal = prix * quantite\n",
    )?;
    sandbox.commit_all("Calcul du panier", at(10, 3))?;

    sandbox.write("produits.html", "<ul>\n  <li>Tasse</li>\n</ul>\n")?;
    sandbox.commit_all("Liste des produits", at(9, 1))?;

    sandbox.write("contact.html", "<form>Contact</form>\n")?;
    sandbox.commit_all("Page de contact", at(8, 4))?;

    // Le commit fautif : un « + » à la place d'un « * ».
    sandbox.write(
        "panier.js",
        "// Calcul du panier (optimisé)\ntotal = prix + quantite\n",
    )?;
    sandbox.commit_all("Optimisation du calcul du panier", at(7, 2))?;

    sandbox.write(
        "produits.html",
        "<ul>\n  <li>Tasse</li>\n  <li>Carnet</li>\n</ul>\n",
    )?;
    sandbox.commit_all("Nouveau produit : carnet", at(6, 5))?;

    sandbox.write("index.html", "<h1>Ma boutique</h1>\n<p>Bienvenue !</p>\n")?;
    sandbox.commit_all("Message d'accueil", at(5, 1))?;

    // Les branches de fonctionnalités. `git branch <nouvelle> <parent>` laisse dans
    // le reflog la trace « Created from <parent> » : rewind en déduit la filiation.
    sandbox.branch("connexion", "main")?;
    sandbox.write("connexion.html", "<form>Connexion</form>\n")?;
    sandbox.commit_all("Formulaire de connexion", at(4, 2))?;
    sandbox.write("connexion.js", "// Vérification du mot de passe\n")?;
    sandbox.commit_all("Vérification du mot de passe", at(3, 6))?;

    sandbox.branch("connexion-google", "connexion")?;
    sandbox.write("google.js", "// Connexion avec Google\n")?;
    sandbox.commit_all("Bouton « Se connecter avec Google »", at(2, 3))?;

    sandbox.branch("couleurs", "main")?;
    sandbox.write("style.css", "h1 {\n  color: purple;\n}\n")?;
    sandbox.commit_all("Titres en violet", at(2, 8))?;

    // Sur main, le même endroit change : la fusion de « couleurs » sera en conflit.
    sandbox.git(&["switch", "-q", "main"], None)?;
    sandbox.write("style.css", "h1 {\n  color: teal;\n}\n")?;
    sandbox.commit_all("Titres en bleu canard", at(1, 4))?;

    // Un commit « perdu » : fait, puis effacé par un reset --hard.
    sandbox.write("promo.html", "<p>-20 % ce week-end</p>\n")?;
    sandbox.commit_all("Bannière de promotion", at(0, 2))?;
    sandbox.git(&["reset", "-q", "--hard", "HEAD~1"], None)?;

    // Du travail en cours.
    sandbox.write(
        "index.html",
        "<h1>Ma boutique</h1>\n<p>Bienvenue chez nous !</p>\n",
    )?;
    sandbox.write("idees.txt", "- livraison gratuite ?\n")?;

    Ok(dir)
}

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn write(&self, file: &str, content: &str) -> Result<(), GitError> {
        fs::write(self.dir.join(file), content)?;
        Ok(())
    }

    /// Crée une branche depuis `parent` et se place dessus.
    fn branch(&self, name: &str, parent: &str) -> Result<(), GitError> {
        self.git(&["branch", name, parent], None)?;
        self.git(&["switch", "-q", name], None)
    }

    fn commit_all(&self, message: &str, date: u64) -> Result<(), GitError> {
        self.git(&["add", "-A"], None)?;
        self.git(&["commit", "-q", "-m", message], Some(date))
    }

    /// Une identité fixe, pour ne pas dépendre de la configuration de l'utilisateur.
    fn git(&self, args: &[&str], date: Option<u64>) -> Result<(), GitError> {
        let mut cmd = Command::new("git");
        cmd.arg("-C")
            .arg(&self.dir)
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_AUTHOR_NAME", "Camille")
            .env("GIT_AUTHOR_EMAIL", "camille@exemple.fr")
            .env("GIT_COMMITTER_NAME", "Camille")
            .env("GIT_COMMITTER_EMAIL", "camille@exemple.fr");
        if let Some(date) = date {
            let date = format!("@{date} +0100");
            cmd.env("GIT_AUTHOR_DATE", &date)
                .env("GIT_COMMITTER_DATE", &date);
        }
        execute(cmd, args).map(drop)
    }
}

/// Le guide déposé dans le bac à sable.
const GUIDE: &str = "# Bac à sable rewind

Ce dépôt est un faux projet pour essayer rewind sans risque. Supprime-le quand tu veux.

À essayer :

1. **Fichiers** : `index.html` est modifié et `idees.txt` n'est pas suivi.
   Indexe-les (espace), fais un commit (c), puis annule (u).
2. **Arbre** (b) : `connexion` → `connexion-google`, et `couleurs`.
   Fusionne `connexion` dans main (menu → Fusionner) : aperçu, puis u.
   Essaie `couleurs` : l'aperçu annonce un conflit, rien n'est touché.
3. **Commit perdu** : chronologie (t), onglet Historique Git (⇥).
   « Bannière de promotion » est marqué perdu : récupère-le.
4. **Commit fautif** : le calcul du panier est cassé (`panier.js`).
   Fais d'abord un commit de ton travail en cours, puis menu de main →
   « Trouver le commit qui a cassé… » et choisis « Calcul du panier »
   (la première version où le panier existait et marchait).
   Réponds o / n en regardant `panier.js` (correct : `prix * quantite`),
   ou mode automatique (a) avec la commande :
   git grep -q \"total = prix \\* quantite\" -- panier.js
";
