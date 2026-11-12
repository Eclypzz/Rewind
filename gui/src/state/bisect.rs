//! La recherche du commit fautif.

use super::*;

/// Le message d'une étape de la recherche du commit fautif, avec l'étape elle-même.
fn bisect_done(step: BisectStep) -> Done {
    let text = match &step {
        BisectStep::Testing {
            commit, remaining, ..
        } => format!(
            "Ton dossier montre la version {} « {} » : teste-la ({remaining} suspects).",
            commit.short, commit.subject
        ),
        BisectStep::Found(culprit) => format!(
            "Coupable trouvé : {} « {} ». Tu es revenu à ton point de départ.",
            culprit.short, culprit.subject
        ),
    };
    Done {
        text,
        bisect: Some(step),
    }
}

impl Workspace {
    // --- La recherche du commit fautif. ---

    /// Lance la recherche : `good` est la dernière version qui marchait.
    pub fn bisect_start(&mut self, good: &str) {
        let good = good.to_string();
        self.run("Début de la recherche", OnSuccess::Nothing, move |repo| {
            repo.bisect_start(&good).map(bisect_done)
        });
    }

    /// Répond à « est-ce que ça marche ? » pour la version affichée.
    pub fn bisect_mark(&mut self, works: bool) {
        self.run("Version suivante", OnSuccess::Nothing, move |repo| {
            repo.bisect_mark(works).map(bisect_done)
        });
    }

    /// Mode automatique : rewind lance la commande sur chaque version à tester.
    pub fn bisect_run(&mut self) {
        let command = self.bisect_command.trim().to_string();
        let label = format!("Recherche automatique (« {command} » sur chaque version)");
        self.run(&label, OnSuccess::Nothing, move |repo| {
            repo.bisect_run(&command).map(bisect_done)
        });
    }

    /// Abandonne la recherche : retour au point de départ.
    pub fn bisect_abort(&mut self) {
        self.run("Abandon de la recherche", OnSuccess::Nothing, |repo| {
            repo.bisect_abort()?;
            Ok("Recherche abandonnée : tu es revenu à ton point de départ.".to_string())
        });
    }

    /// Ferme le résultat d'une recherche terminée.
    pub fn close_bisect(&mut self) {
        self.bisect = None;
        self.go_to(Page::Bisect);
    }
}
