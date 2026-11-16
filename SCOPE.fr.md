# rewind — Périmètre du projet

*[English](SCOPE.md) · Français*

> Document de référence. Toute nouvelle idée est comparée à ce périmètre :
> soit elle entre dans la version en cours, soit elle attend une version suivante.

## Vision

**Ne plus jamais être perdu dans son propre projet.**

rewind a deux missions :

1. **Simplifier Git** : des actions simples, et chaque action peut être annulée.
2. **Donner une vue aérienne du projet et de son cycle de vie** : une carte des
   fonctionnalités (branches), de leurs versions, et un retour en arrière facile
   et visuel, pour retrouver rapidement l'origine d'un problème.

Exemple type : un étudiant fait un mauvais commit, ou s'aperçoit qu'après
plusieurs commits certaines fonctionnalités ne marchent plus. Avec rewind, il
revient en arrière sur ses fichiers sans risque et trouve vite la cause.

## Règle d'or

**Aucune action faite avec l'outil ne doit pouvoir faire perdre du travail.**

Avant chaque opération risquée, l'outil crée automatiquement un point de
sauvegarde (référence Git cachée `refs/rewind/...`), sans toucher aux fichiers
du projet.

## Utilisateur cible

Développeur débutant ou intermédiaire qui connaît les bases de Git mais a peur
de casser quelque chose.

---

## V1 — Dans le périmètre

| Domaine        | Fonctionnalités |
|----------------|-----------------|
| HUD            | Branche actuelle, fichiers modifiés / indexés / non suivis, avance ou retard sur le distant |
| Actions        | Indexer / désindexer un fichier, commit, créer / changer / renommer / supprimer une branche, fetch, pull, push |
| Arbre          | Carte des branches en arborescence (fonctionnalités et sous-fonctionnalités), panneau des versions (commits) de la branche sélectionnée, menu contextuel au clic droit ou au clavier |
| Filiation      | rewind enregistre de quelle branche part chaque nouvelle branche ; pour les branches créées ailleurs, il la déduit (reflog, point de départ commun) |
| Sécurité       | Aperçu et confirmation avant toute action risquée, snapshot automatique |
| Chronologie    | Historique lisible des actions (outil + reflog Git), avec horodatage |
| Annulation     | « Annuler la dernière action » et « Revenir à ce point » |
| Récupération   | Retrouver un commit perdu ou une branche supprimée |

## V1 — Hors périmètre (volontairement)

- Merge, rebase, résolution de conflits (la V1 signale seulement un conflit en cours) :
  le menu de l'arbre affiche « Fusionner (V2) » sans le proposer
- Statuts des branches, historique d'un fichier, recherche du commit fautif (V2)
- IA (V3)
- Interface graphique (V4)
- Submodules, LFS, plusieurs dépôts ouverts en même temps
- Gestion de l'authentification (déléguée au Git installé)

## Limites assumées

- **Un push ne s'annule pas réellement** : l'outil propose un `revert`
  (nouveau commit inverse) et avertit clairement. ✅ (16/11/2026) : annuler, revenir
  avant une action ou « revenir ici » sont refusés s'ils retiraient d'une branche des
  commits déjà sur sa branche distante ; le terminal et l'application proposent alors
  de les défaire par un commit inverse (aperçu, annulable). Exception : annuler une
  récupération du distant (pull) reste permis (la branche est seulement en retard). Un
  revert qui buterait sur un conflit est refusé sans rien toucher.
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

### État (novembre 2026)

- ✅ Les 4 critères sont couverts par des tests (`core/tests/shadow.rs`).
- ✅ Dans le HUD : sauvegarde automatique toutes les 30 s pendant que rewind est ouvert,
  onglets « Sauvegardes auto » et « Corbeille » dans la chronologie, « · ombre » dans
  l'arbre et l'en-tête.
- ✅ **Mode tâche de fond** (12/11/2026) : `rewind watch [dossiers…]` ou
  `rewind watch --recents` sauvegarde toutes les 30 s sans le HUD, jusqu'à `Ctrl+C` ;
  un dépôt en erreur n'arrête pas les autres. Démarrage avec Windows : raccourci dans
  `shell:startup` (documenté, pas automatisé).
- ✅ **Stockage hors du dépôt** (12/11/2026) : une copie des ombres dans un dépôt Git
  nu par projet (`<config rewind>/sauvegardes/<projet>-<empreinte>`), mise à jour après
  chaque sauvegarde (HUD, application, `rewind watch`). Projet reconnu par l'adresse de
  `origin` (sinon le chemin du dossier). Dans un dépôt recloné, les sauvegardes absentes
  sont proposées dans la corbeille et importées comme ombres gardées.
  Limite : deux adresses différentes du même distant (https et ssh) donnent deux copies.
- ✅ **Branche fusionnée** (12/11/2026) : l'ombre d'une branche fusionnée dans son
  parent part aussi en corbeille (7 jours), comme celle d'une branche supprimée ; la
  branche elle-même n'est pas touchée. Exception : la branche actuelle garde son ombre
  (on la continue peut-être). Détection : celle de l'arbre (`merged_into`), qui ne voit
  pas les fusions faites sur le serveur ou par « squash » (d'où la corbeille plutôt
  qu'une suppression).

**La V1.5 est terminée.**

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

- **V1** ✅ : HUD, actions de base, chronologie et annulation, arbre des branches
- **V1.5** ✅ : mémoire locale (branches fantômes, sauvegardes automatiques, corbeille
  des branches supprimées ou fusionnées, `rewind watch`, copie hors du dépôt)
- **V2** ✅ : voyager dans le temps et comprendre (détail ci-dessous)
- **V3** : IA (détail ci-dessous)
- **V4** (commencée, avancée avant la V3 : une interface graphique d'abord) : interface
  graphique branchée sur le même `core`, avec la carte du projet en vrai graphique
  (bulles, liens courbes). **egui** plutôt que Tauri : interface 100 % Rust dessinée par
  la carte graphique, sans navigateur embarqué (Tauri embarque WebView2, bien plus
  gourmand en mémoire). Première version : fichiers, arbre en bulles avec menu au clic
  droit, chronologie, annuler, pull / push, choix du dépôt, sauvegarde auto ; Git tourne
  en arrière-plan (la fenêtre ne gèle jamais). Fonctions avancées portées ✅ : conflits,
  versions d'un fichier (barre de temps, comparaison, retour), commit fautif (à la main
  ou automatique), assemblage, rebase, et la chronologie complète (historique Git et
  commits perdus, sauvegardes auto, corbeille des branches) : l'application fait
  désormais tout ce que fait le terminal. Animations fluides (fondus, indicateur qui
  glisse, bulles au survol).

  **Mémoire (mesurée le 12/11/2026, version optimisée, Windows, carte AMD) :**

  | Variante | Mémoire (working set) |
  |----------|----------------------|
  | Fenêtre egui vide (plancher) | 142 Mo |
  | rewind-gui, rendu OpenGL (glow, choisi) | 145 Mo |
  | rewind-gui, rendu wgpu + Vulkan | 223 Mo |
  | rewind-gui, rendu wgpu + DirectX 12 | 300 Mo |
  | Sans accélération matérielle | ne démarre pas (pas d'OpenGL logiciel) |

  rewind lui-même ne coûte que 3 à 4 Mo : le reste est le pilote OpenGL et le cadre
  d'egui, incompressibles sans changer de bibliothèque d'interface. On garde glow.
- **V3** (IA) : repoussée après l'interface graphique.
- **rewind-notes** (décidé le 12/11/2026) : les notes synchronisées avec le code
  forment un outil à part, construit sur `rewind-core`, avec son propre périmètre :
  [`notes/SCOPE.md`](notes/SCOPE.md)
- **HUD cliquable** ✅ (première version, novembre 2026) : tout raccourci affiché est un
  bouton (détecté à l'écran : touche sur fond gris), fichiers, lignes des listes, onglets,
  menus et choix cliquables ; molette partout. À affiner selon l'usage réel.

### V2 — Voyager dans le temps et comprendre

| Domaine              | Fonctionnalités |
|----------------------|-----------------|
| Cycle de vie         | Statut de chaque branche dans l'arbre (en cours, fusionnée, abandonnée) ; une branche fusionnée ou supprimée reste sur la carte sous forme de fiche légère (nom, parent, dates, dernier commit) |
| Versions d'un fichier| Historique d'un seul fichier, restauration d'un seul fichier à une version donnée, barre de temps pour faire défiler les versions |
| Trouver la cause     | « Chercher le commit qui a cassé » : recherche par dichotomie (`git bisect`) visuelle, manuelle (« ça marche ? oui / non ») ou automatique (lancement des tests à chaque étape) |
| Merge                | Aperçu du merge sans rien toucher (`git merge-tree`), merge annulable depuis le menu, explication des conflits, résolution automatique des faux conflits (espaces, fins de ligne), proposition de lancer la compilation ou les tests après le merge |
| Assemblage de versions | Combiner des versions de fonctionnalités qui n'ont jamais coexisté (ex. F1 v2 + F2 v3) sur une **branche d'essai**, avec aperçu ; les branches d'origine ne sont jamais touchées |
| Diffs                | Différences entre deux versions d'une branche ou d'un fichier |
| Rebase               | Rebase annulable |

#### État de la V2

- ✅ **Trouver la cause** : recherche par dichotomie écrite dans rewind (pas `git bisect`),
  sur les commits de la branche (premier parent). Mode manuel (o / n) ou automatique
  (une commande : code 0 = ça marche). Exige que tout soit commité, bloque les autres
  actions pendant la recherche, revient toujours au point de départ, et reprend après
  une fermeture de rewind. Lancement : menu de la branche actuelle dans l'arbre.
- ✅ **Merge avec aperçu** : simulation en mémoire (`git merge-tree`) : commits apportés,
  fichiers modifiés, conflits ; à jour / avance rapide / fusion ; faux conflits d'espaces
  réglés automatiquement (`-X ignore-space-change`) ; fusion annulable ; « Fusionner dans
  la branche actuelle… » dans le menu des autres branches. Une fusion qui laisserait de
  vrais conflits est refusée (rien n'est touché).
- ✅ **Résolution des conflits** : la fusion peut être lancée malgré des conflits ; vue de
  résolution avec, pour chaque conflit, « ta version » et « leur version » ; par fichier :
  garder ma version, garder la leur, ou « corrigé moi-même » (refusé s'il reste des
  marqueurs) ; terminer, ou abandonner (retour exact à l'état d'avant) ; une fusion
  terminée s'annule d'un coup avec u. La vue s'ouvre aussi pour une fusion lancée hors
  de rewind, et reprend après une fermeture.
- ✅ **Pull quand les deux côtés ont avancé** : il fusionne le distant (et ouvre la
  résolution s'il y a des conflits).
- ✅ **Versions d'un fichier** : historique d'un seul fichier (suit les renommages), barre
  de temps (●──●──◉), ce que chaque version a changé (diff), retour du fichier à une
  version sans toucher aux autres (annulable). Touche `v` sur un fichier ; `c` compare
  deux versions quelconques.
- ✅ **Cycle de vie** : « fusionnée dans <parent> » dans l'arbre (fusion en avance rapide
  comprise) ; une branche supprimée reste sur la carte en fantôme (fusionnée ou
  abandonnée), avec recréation ou retrait de la carte. Une branche supprimée hors de
  rewind (`git branch -D`) est retrouvée grâce au reflog de HEAD.
- ✅ **Assemblage de versions** : « F1 v2 + F2 v3 » sur une branche d'essai rattachée à F1,
  avec aperçu ; branches d'origine intactes ; annulable d'un coup ; conflits → résolution.
- ✅ **Rebase annulable** : aperçu (commits rejoués, conflits probables, commits déjà
  envoyés) ; un rebase qui s'arrêterait sur un conflit est refusé sans rien toucher.

**Limites assumées de la V2** :
- Recherche du commit fautif : sur les commits « principaux » de la branche (premier parent).
- Rebase : pas de résolution de conflits commit par commit (une fusion est proposée).
- Assemblage : Git combine le texte ; la vérification que tout fonctionne ensemble est
  à faire par les tests (et l'aide de l'IA en V3).

**La V2 est terminée.**

### rewind-notes

Les notes liées au code et la documentation vivante sont devenues un outil à part,
construit sur `rewind-core` : périmètre, analyse de l'existant et étapes N1 à N5 dans
[`notes/SCOPE.md`](notes/SCOPE.md). La seule évolution demandée à rewind est une
action publique et annulable pour modifier un passage de fichier (`apply_edit`).

### V3 — IA

- Messages de commit générés à partir des changements
- « Explique-moi » : ce qui s'est passé, une erreur Git, un conflit, en langage simple
- Aide à la résolution des conflits
- **Assemblage intelligent** : quand des versions combinées ne compilent pas ou ne
  passent pas les tests (conflit sémantique), l'IA propose une correction et
  l'explique. Tout reste sur la branche d'essai ; rien n'est garanti, mais tout
  est vérifié et réversible.
