//! Les actions simples : fichiers, commit, annulation, branches, fusion, rebase, réseau.

use super::*;

impl Workspace {
    /// Indexe un fichier, ou le retire du commit s'il est déjà indexé.
    pub fn toggle_file(&mut self, file: &FileEntry, staged: bool) {
        // `clone` : la closure doit posséder le fichier, pas l'emprunter.
        let file = file.clone();
        if staged {
            self.run("Retrait du commit", OnSuccess::Nothing, move |repo| {
                repo.unstage(&file)
            });
        } else {
            self.run("Ajout au commit", OnSuccess::Nothing, move |repo| {
                repo.stage(&file)
            });
        }
    }

    pub fn stage_all(&mut self) {
        self.run("Ajout de tous les fichiers", OnSuccess::Nothing, |repo| {
            repo.stage_all()
        });
    }

    pub fn commit(&mut self) {
        let message = self.commit_message.clone();
        // Le message n'est effacé qu'en cas de réussite : un échec ne le perd pas.
        self.run("Commit", OnSuccess::ClearMessage, move |repo| {
            repo.commit(&message)
        });
    }

    pub fn undo(&mut self) {
        self.run("Annulation", OnSuccess::Nothing, |repo| repo.undo_last());
    }

    pub fn ask_rewind(&mut self, entry: JournalEntry) {
        let preview = self
            .repo
            .load_snapshot(&entry.snapshot)
            .and_then(|snapshot| self.repo.preview_restore(&snapshot));
        match preview {
            Ok(preview) => self.dialog = Some(Dialog::Rewind { entry, preview }),
            Err(error) => self.fail(error),
        }
    }

    pub fn rewind(&mut self, entry: &JournalEntry) {
        let entry = entry.clone();
        self.run("Retour en arrière", OnSuccess::Nothing, move |repo| {
            repo.rewind_to(&entry)
        });
    }

    pub fn switch_branch(&mut self, name: &str) {
        let name = name.to_string();
        self.run("Changement de branche", OnSuccess::Nothing, move |repo| {
            repo.switch_branch(&name)
        });
    }

    pub fn create_branch(&mut self, name: &str, from: &str) {
        let name = name.trim().to_string();
        let from = from.to_string();
        let select = OnSuccess::Select(name.clone());
        self.run("Création de la branche", select, move |repo| {
            repo.create_branch(&name, &from)
        });
    }

    pub fn delete_branch(&mut self, name: &str) {
        let name = name.to_string();
        self.run(
            "Suppression de la branche",
            OnSuccess::Nothing,
            move |repo| repo.delete_branch(&name),
        );
    }

    pub fn restore_archived(&mut self, name: &str) {
        let name = name.to_string();
        self.run(
            "Recréation de la branche",
            OnSuccess::Nothing,
            move |repo| repo.restore_archived(&name),
        );
    }

    pub fn ask_merge(&mut self, source: &str) {
        match self.repo.merge_preview(source) {
            Ok(preview) if preview.kind == MergeKind::UpToDate => {
                self.notice = Some(Notice {
                    ok: true,
                    text: format!(
                        "Rien à fusionner : {} contient déjà tout le travail de {source}.",
                        preview.target
                    ),
                })
            }
            Ok(preview) => self.dialog = Some(Dialog::Merge { preview }),
            Err(error) => self.fail(error),
        }
    }

    pub fn merge(&mut self, source: &str) {
        let source = source.to_string();
        self.run("Fusion", OnSuccess::Nothing, move |repo| {
            repo.merge_with_conflicts(&source)
        });
    }

    pub fn fetch(&mut self) {
        self.run("Lecture du dépôt distant", OnSuccess::Nothing, |repo| {
            repo.fetch()
        });
    }

    pub fn pull(&mut self) {
        self.run("Récupération (pull)", OnSuccess::Nothing, |repo| {
            repo.pull()
        });
    }

    pub fn ask_push(&mut self) {
        match self.repo.push_preview() {
            Ok(preview) if preview.commits.is_empty() && !preview.sets_upstream => {
                self.notice = Some(Notice {
                    ok: true,
                    text: format!(
                        "Rien à envoyer : {} est à jour sur {}.",
                        preview.branch, preview.target
                    ),
                })
            }
            Ok(preview) => self.dialog = Some(Dialog::Push { preview }),
            Err(error) => self.fail(error),
        }
    }

    pub fn push(&mut self) {
        self.run("Envoi (push)", OnSuccess::Nothing, |repo| repo.push());
    }

    // --- Le rebase. ---

    /// Montre ce que ferait le rebase de la branche actuelle sur `onto`.
    pub fn ask_rebase(&mut self, onto: &str) {
        match self.repo.rebase_preview(onto) {
            Ok(preview) if preview.up_to_date => {
                self.notice = Some(Notice {
                    ok: true,
                    text: format!(
                        "Rien à rebaser : {} part déjà du dernier commit de {onto}.",
                        preview.branch
                    ),
                })
            }
            Ok(preview) => self.dialog = Some(Dialog::Rebase { preview }),
            Err(error) => self.fail(error),
        }
    }

    pub fn rebase(&mut self, onto: &str) {
        let onto = onto.to_string();
        self.run("Rebase", OnSuccess::Nothing, move |repo| repo.rebase(&onto));
    }

    /// Défait des commits déjà envoyés par des commits inverses (annulable).
    pub fn revert_commits(&mut self, commits: &[String]) {
        let commits = commits.to_vec();
        self.run("Commit inverse", OnSuccess::Nothing, move |repo| {
            repo.revert_commits(&commits)
        });
    }
}
