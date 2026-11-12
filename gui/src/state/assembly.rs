//! L'assemblage de deux versions dans une branche d'essai.

use super::*;

/// L'assemblage en préparation : une branche et une version de chaque côté.
/// Les tableaux `[_; 2]` rangent les deux côtés : 0 = la première, 1 = la seconde.
#[derive(Default)]
pub struct AssemblyDraft {
    pub branches: [Option<String>; 2],
    /// Les versions de chaque branche, de la plus ancienne à la plus récente.
    pub versions: [Vec<Version>; 2],
    /// La version choisie de chaque côté (indice dans `versions`).
    pub chosen: [Option<usize>; 2],
    /// Le nom de la branche d'essai (proposé, modifiable).
    pub name: String,
    /// Ce que donnerait l'assemblage, calculé sans rien toucher.
    pub preview: Option<MergePreview>,
}

impl AssemblyDraft {
    /// (commit, libellé) de la version choisie d'un côté : « connexion v2 ».
    pub fn choice(&self, side: usize) -> Option<(String, String)> {
        let branch = self.branches[side].as_ref()?;
        let version = self.versions[side].get(self.chosen[side]?)?;
        Some((
            version.commit.clone(),
            format!("{branch} v{}", version.number),
        ))
    }
}

impl Workspace {
    // --- L'assemblage de deux versions. ---

    /// Ouvre la page d'assemblage, avec `first` comme première branche.
    pub fn start_assembly(&mut self, first: &str) {
        self.assembly = AssemblyDraft::default();
        self.go_to(Page::Assemble);
        self.assembly_choose_branch(0, first);
    }

    /// Choisit la branche d'un côté ; ses versions arrivent en arrière-plan.
    pub fn assembly_choose_branch(&mut self, side: usize, branch: &str) {
        self.assembly.branches[side] = Some(branch.to_string());
        self.assembly.versions[side].clear();
        self.assembly.chosen[side] = None;
        self.assembly.preview = None;
        let repo = self.repo.clone();
        let branch = branch.to_string();
        self.assembly_versions[side].start(move || repo.branch_versions(&branch, VERSIONS_LIMIT));
    }

    /// Choisit la version d'un côté. Dès que les deux sont choisies, rewind
    /// propose un nom et calcule l'aperçu.
    pub fn assembly_choose_version(&mut self, side: usize, index: usize) {
        self.assembly.chosen[side] = Some(index);
        self.assembly.preview = None;
        let (Some((first, first_label)), Some((second, second_label))) =
            (self.assembly.choice(0), self.assembly.choice(1))
        else {
            return;
        };
        // Nom proposé : « essai-connexion-v1-couleurs-v2 ».
        self.assembly.name = format!("essai-{first_label}-{second_label}").replace(' ', "-");
        let repo = self.repo.clone();
        self.assembly_preview
            .start(move || repo.assembly_preview(&first, &first_label, &second, &second_label));
    }

    /// Crée la branche d'essai et y assemble les deux versions (annulable).
    pub fn assemble(&mut self) {
        let (Some(first_branch), Some((first, first_label)), Some((second, second_label))) = (
            self.assembly.branches[0].clone(),
            self.assembly.choice(0),
            self.assembly.choice(1),
        ) else {
            return;
        };
        let name = self.assembly.name.trim().to_string();
        let select = OnSuccess::Select(name.clone());
        self.run("Assemblage", select, move |repo| {
            repo.assemble(
                &name,
                &first_branch,
                &first,
                &first_label,
                &second,
                &second_label,
            )
        });
    }

    pub(super) fn poll_assembly(&mut self) {
        for side in 0..2 {
            match self.assembly_versions[side].poll() {
                Some(Ok(versions)) => self.assembly.versions[side] = versions,
                Some(Err(error)) => self.fail(error),
                None => {}
            }
        }
        match self.assembly_preview.poll() {
            Some(Ok(preview)) => self.assembly.preview = Some(preview),
            Some(Err(error)) => self.fail(error),
            None => {}
        }
    }
}
