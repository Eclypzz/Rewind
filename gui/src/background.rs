//! Un travail lancé dans un autre fil d'exécution, dont la fenêtre récupère le
//! résultat sans jamais l'attendre.
//!
//! Pourquoi : sous Windows, chaque commande `git` coûte 50 à 80 ms. Lancées depuis
//! le fil qui dessine la fenêtre, quelques commandes suffisent à la geler. On les
//! lance donc ailleurs, et à chaque image la fenêtre demande « c'est prêt ? ».

use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Le résultat à venir d'un travail en arrière-plan.
///
/// `<T>` : un type *générique*. `Pending<Reading>` attend une relecture du dépôt,
/// `Pending<Result<FileView, GitError>>` les versions d'un fichier, etc. : le même
/// code sert à tous.
pub struct Pending<T> {
    /// Le bout « réception » d'un canal ; le fil de travail garde l'autre bout.
    /// `None` quand rien n'est en cours.
    receiver: Option<Receiver<T>>,
}

// `Default` écrit à la main : la version automatique (`derive`) exigerait que `T`
// ait lui-même une valeur par défaut, ce qui est inutile ici.
impl<T> Default for Pending<T> {
    fn default() -> Self {
        Pending { receiver: None }
    }
}

// `T: Send + 'static` : le résultat doit pouvoir traverser d'un fil à l'autre
// (`Send`) et ne contenir aucun emprunt (`'static`).
impl<T: Send + 'static> Pending<T> {
    /// Lance `job` dans un nouveau fil. Un travail encore en cours est abandonné :
    /// son résultat ne sera jamais lu, seul le plus récent compte.
    pub fn start(&mut self, job: impl FnOnce() -> T + Send + 'static) {
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            // Si personne n'attend plus le résultat, l'envoi échoue : sans gravité.
            let _ = sender.send(job());
        });
        self.receiver = Some(receiver);
    }

    /// Le résultat, s'il est arrivé (sans attendre).
    pub fn poll(&mut self) -> Option<T> {
        let receiver = self.receiver.as_ref()?;
        match receiver.try_recv() {
            Ok(result) => {
                self.receiver = None;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            // Le fil s'est arrêté sans répondre (il a planté) : on n'attend plus.
            Err(TryRecvError::Disconnected) => {
                self.receiver = None;
                None
            }
        }
    }

    /// Vrai tant qu'un travail tourne.
    pub fn is_running(&self) -> bool {
        self.receiver.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn wait<T: Send + 'static>(pending: &mut Pending<T>) -> Option<T> {
        for _ in 0..500 {
            if let Some(result) = pending.poll() {
                return Some(result);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn le_resultat_arrive_sans_bloquer() {
        let mut pending = Pending::default();
        pending.start(|| {
            std::thread::sleep(Duration::from_millis(50));
            42
        });
        assert!(pending.is_running());
        assert_eq!(pending.poll(), None, "pas encore prêt, et on n'attend pas");
        assert_eq!(wait(&mut pending), Some(42));
        assert!(!pending.is_running());
    }

    #[test]
    fn seul_le_travail_le_plus_recent_compte() {
        let mut pending = Pending::default();
        pending.start(|| {
            std::thread::sleep(Duration::from_millis(100));
            "ancien"
        });
        pending.start(|| "récent");
        assert_eq!(wait(&mut pending), Some("récent"));
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(pending.poll(), None, "l'ancien résultat est jeté");
    }
}
