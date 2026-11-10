# rewind — Périmètre du projet

> Document de référence. Toute nouvelle idée est comparée à ce périmètre :
> soit elle entre dans la version en cours, soit elle attend une version suivante.

## Vision

Un HUD dans le terminal pour utiliser Git sans peur : des actions simples,
et chaque action peut être annulée.

## Règle d'or

**Aucune action faite avec l'outil ne doit pouvoir faire perdre du travail.**

Avant chaque opération risquée, l'outil crée automatiquement un point de
sauvegarde (référence Git cachée `refs/rewind/...`), sans toucher aux fichiers
de l'utilisateur.

## Utilisateur cible

Développeur débutant ou intermédiaire qui connaît les bases de Git mais a peur
de casser quelque chose.

---

## V1 — Dans le périmètre

| Domaine        | Fonctionnalités |
|----------------|-----------------|
| HUD            | Branche actuelle, fichiers modifiés / indexés / non suivis, avance ou retard sur le distant |
| Actions        | Indexer / désindexer un fichier, commit, créer / changer de branche, pull, push |
| Sécurité       | Aperçu et confirmation avant toute action risquée, snapshot automatique |
| Chronologie    | Historique lisible des actions (outil + reflog Git), avec horodatage |
| Annulation     | « Annuler la dernière action » et « Revenir à ce point » |
| Récupération   | Retrouver un commit perdu ou une branche supprimée |

## V1 — Hors périmètre (volontairement)

- Merge, rebase, résolution de conflits (la V1 signale seulement un conflit en cours)
- IA (V3)
- Interface graphique (V4, Tauri)
- Submodules, LFS, plusieurs dépôts ouverts en même temps
- Gestion de l'authentification (déléguée au Git installé)

## Limites assumées

- **Un push ne s'annule pas réellement** : l'outil propose un `revert`
  (nouveau commit inverse) et avertit clairement.
- **Les actions faites hors de l'outil** ne sont protégées que par le reflog
  de Git, sans les snapshots de l'outil.

---

## Choix techniques

- **Langage** : Rust
- **Interface** : Ratatui (terminal)
- **Pilotage de Git** : appel du binaire `git` installé (comportement identique,
  authentification gérée par Git)
- **Plateforme** : Windows d'abord, code compatible Linux / macOS
- **Architecture** : séparation stricte entre `core` (logique Git) et `tui` (affichage)

## Critères de réussite de la V1

Scénarios couverts par des tests automatisés :

1. Commit puis annulation → retour exact à l'état précédent
2. Modifications non commitées effacées par erreur → récupérées
3. Branche supprimée → restaurée
4. Changement de branche avec du travail en cours → rien n'est perdu
5. README avec un GIF de démo

## Feuille de route

- **V1** : HUD, actions de base, chronologie et annulation
- **V2** : merge et rebase annulables, graphe des commits, affichage des diffs
- **V3** : IA (messages de commit, « explique-moi », aide aux conflits)
- **V4** : interface graphique Tauri branchée sur le même `core`
