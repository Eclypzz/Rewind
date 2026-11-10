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
  de Git, sans les snapshots de l'outil (réponse prévue en V1.5).

---

## V1.5 — Mémoire locale

**Objectif** : protéger aussi le travail **jamais commité** contre les actions faites
hors de rewind (`git reset --hard`, « resync with base » dans un autre outil, etc.).

### Branches fantômes

Chaque branche a son « ombre », qui la suit et sauvegarde son avancement :

```text
main ──●──●
           \
1           ●────────●             ← vrais commits
             \        \
ombre de 1    ○──○──○──○──○──○     ← sauvegardes automatiques
```

| Domaine         | Fonctionnalités |
|-----------------|-----------------|
| Stockage        | Une référence cachée par branche : `refs/rewind/shadow/<branche>`. Jamais une vraie branche (pas de pollution de la liste, pas de push accidentel, pas de collision de noms) |
| Sauvegarde      | Commit automatique sur l'ombre, uniquement si le dossier de travail a changé, pendant que le HUD est ouvert (intervalle de 30 à 60 s) |
| Historique      | Sauvegardes chaînées entre elles ; quand la branche reçoit un vrai commit, l'ombre s'y raccroche |
| Restauration    | Sauvegardes visibles dans la chronologie, avec aperçu ; restauration de tout le dossier ou d'un seul fichier |
| Cycle de vie    | Branche supprimée ou détectée comme fusionnée → ombre en corbeille 7 jours → suppression. Option « garder cette ombre » |
| Affichage       | Dans le HUD sous la forme « 1 · ombre » |

### Points d'attention

- **Détection du merge peu fiable** (squash, rebase merge, merge sur le serveur) :
  d'où la corbeille plutôt qu'une suppression immédiate.
- **Fichiers ignorés** (`.env`, `node_modules`…) : non sauvegardés. Une liste
  d'exceptions pourra être ajoutée.
- **Secrets** : les sauvegardes peuvent contenir des mots de passe présents dans les
  fichiers. Elles restent locales (un push normal n'envoie pas `refs/rewind/`) ;
  à documenter clairement dans le README.

### Plus tard (dans la V1.5)

- **Mode tâche de fond** `rewind watch` : protection même quand le HUD est fermé.
- **Stockage hors du dépôt** (`~/.rewind/<projet>/`) : survit à une suppression du
  dossier ou à un reclonage, ce que des ombres stockées dans `.git` ne permettent pas.

### Critères de réussite de la V1.5

1. Travail jamais commité écrasé par un `git reset --hard` fait hors de rewind → récupéré
2. Un seul fichier restauré depuis une sauvegarde, sans toucher aux autres
3. Ombre qui suit la branche après un vrai commit
4. Branche supprimée → ombre en corbeille, toujours restaurable pendant 7 jours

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
- **V1.5** : mémoire locale (branches fantômes, sauvegardes automatiques, corbeille)
- **V2** : merge et rebase annulables, graphe des commits, affichage des diffs
- **V3** : IA (messages de commit, « explique-moi », aide aux conflits)
- **V4** : interface graphique Tauri branchée sur le même `core`
