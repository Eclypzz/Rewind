# rewind

*[English](README.md) · Français*

[![CI](https://github.com/Eclypzz/rewind/actions/workflows/ci.yml/badge.svg)](https://github.com/Eclypzz/rewind/actions/workflows/ci.yml)

> *Because git sucks.* Ou plutôt : parce que Git ne devrait pas faire peur.

**rewind** est un HUD Git dans le terminal, écrit en Rust. Il simplifie les commandes
de tous les jours, rend **chaque action annulable**, et donne une **vue aérienne du
projet** : ses fonctionnalités (branches), leurs versions et leur histoire.

![Démo de rewind](docs/demo.svg)

*Cette démo est générée par le code : un scénario pilote rewind sur le bac à sable (un
vrai dépôt), vérifie que chaque écran montre bien ce qu'annonce sa légende, puis le
capture. Au programme : un commit, un commit perdu retrouvé, la carte du projet, une
fusion en conflit résolue, le commit fautif trouvé tout seul et la barre de temps d'un
fichier (voir [Régénérer la démo](#régénérer-la-démo)).*

---

## Pourquoi

Avec Git, on finit tous par se perdre : un mauvais commit, un `reset --hard` de trop,
une branche supprimée, des fonctionnalités qui ne marchent plus sans savoir depuis
quand. Revenir en arrière est possible, mais il faut connaître le reflog, les refs,
les options obscures… au pire moment.

rewind part d'une règle simple :

> **Aucune action faite avec rewind ne doit pouvoir faire perdre du travail.**

## Ce que fait rewind

| | |
|---|---|
| **HUD** | Branche, avance et retard sur le distant, fichiers prêts à commit, modifiés et non suivis, mis à jour en continu |
| **Actions simples** | Indexer, retirer, commit, créer / changer / renommer / supprimer une branche, fetch, pull, push |
| **Tout est annulable** | `u` annule la dernière action ; l'appuyer de nouveau la rétablit |
| **Chronologie** | Toutes les actions passées ; revenir juste avant n'importe laquelle, avec un aperçu |
| **Récupération** | L'historique Git (reflog) traduit en français : un commit effacé par une commande tapée ailleurs est signalé « perdu » et récupérable |
| **Fusionner avec aperçu** | Avant de fusionner une branche : commits apportés, fichiers modifiés et conflits, calculés sans rien toucher. Les faux conflits d'espaces sont réglés seuls. Annulable |
| **Résoudre les conflits** | Pour chaque conflit, ta version et la leur côte à côte ; par fichier : garder la tienne, la leur, ou ta propre correction. Abandonner remet tout comme avant ; une fusion terminée s'annule d'un coup. Le pull fusionne aussi quand les deux côtés ont avancé |
| **Trouver le commit fautif** | « Ça marche ? oui / non » : rewind cherche par dichotomie le commit qui a cassé quelque chose (100 commits ≈ 7 essais), ou le trouve seul en lançant une commande de test comme `cargo test` |
| **Mémoire locale** | Chaque branche a son « ombre » : toutes les 30 s, le travail jamais commité est sauvegardé s'il a changé, pendant que rewind est ouvert ou en tâche de fond avec `rewind watch`. Restaurer tout le dossier ou un seul fichier ; l'ombre d'une branche supprimée ou fusionnée reste 7 jours en corbeille |
| **Carte du projet** | Les branches en arbre (fonctionnalités et sous-fonctionnalités) et les versions numérotées de chacune ; « fusionnée dans main » ; une branche supprimée reste sur la carte, recréable |
| **Versions d'un fichier** | La barre de temps d'un seul fichier (même renommé), ce que chaque version a changé, et le retour à n'importe quelle version sans toucher aux autres |
| **Assembler des versions** | « La fonctionnalité 1 en version 2 avec la fonctionnalité 2 en version 3 » : combinées sur une branche d'essai, après un aperçu, sans toucher aux branches d'origine |
| **Rebase annulable** | Rejouer sa branche par-dessus une autre, après un aperçu ; refusé sans rien toucher s'il butait sur un conflit |
| **Aperçus** | Avant chaque retour en arrière et chaque envoi : ce qui va changer, fichier par fichier |

## Installation

### Télécharger (sans installer Rust)

Sur la page [Releases](https://github.com/Eclypzz/rewind/releases), prends l'archive de
ton système (Windows `.zip` ou Linux `.tar.gz`) et décompresse-la. Elle contient
`rewind` (le HUD, à lancer dans un terminal) et `rewind-gui` (l'application). Il faut
seulement [Git](https://git-scm.com) 2.31 ou plus récent.

Sous Windows, un avertissement « Windows a protégé votre ordinateur » peut s'afficher :
les exécutables ne sont pas signés (une signature coûte cher). « Informations
complémentaires », puis « Exécuter quand même ».

Les archives sont construites automatiquement par GitHub Actions à chaque nouvelle
étiquette `v…` ([release.yml](.github/workflows/release.yml)).

### Compiler soi-même

Il faut [Rust](https://rustup.rs) (une version stable récente) et
[Git](https://git-scm.com) 2.31 ou plus récent.

```bash
git clone https://github.com/Eclypzz/rewind.git
cd rewind
cargo install --path tui
```

Puis, dans n'importe quel dépôt Git :

```bash
rewind
```

Lancé hors d'un dépôt, rewind propose les **dépôts ouverts récemment**, ou d'en taper
le chemin. Dans rewind, `o` ramène à cet écran pour changer de projet.

### La protection continue : `rewind watch`

Le HUD ne sauvegarde ton travail non commité que pendant qu'il est ouvert.
`rewind watch` le fait en tâche de fond, sans interface, jusqu'à `Ctrl+C` :

```bash
rewind watch                 # le dépôt du dossier courant
rewind watch ~/projets/a ~/projets/b
rewind watch --recents       # tous les dépôts ouverts récemment
```

Toutes les 30 secondes, chaque dépôt dont le travail a changé est sauvegardé dans
l'ombre de sa branche ; les sauvegardes se retrouvent ensuite dans la chronologie
(onglet « Sauvegardes auto »). Pour qu'il démarre avec Windows, place un raccourci
vers `rewind watch --recents` dans le dossier `shell:startup` (Win + R, puis ce nom).

### Même si le dossier disparaît : la copie hors du dépôt

Les sauvegardes vivent dans le dossier `.git` du projet : supprimer le dossier, ou
recloner le projet, les emporterait. rewind en garde donc une copie dans
`%APPDATA%\rewind\sauvegardes` (`~/.config/rewind/sauvegardes` sous Linux), un petit
dépôt Git par projet, mis à jour après chaque sauvegarde.

Rouvre le projet recloné avec rewind : l'onglet « Corbeille » de la chronologie
annonce les sauvegardes retrouvées (`i` dans le terminal, « Les récupérer » dans
l'application). Le projet est reconnu par l'adresse de son dépôt distant (`origin`),
ou, sans distant, par le chemin de son dossier.

### L'application graphique

rewind existe aussi en vraie application, avec la carte du projet en bulles :

![L'application graphique de rewind](docs/gui-arbre.png)

```bash
cargo install --path gui
rewind-gui
```

Elle est écrite avec [egui](https://github.com/emilk/egui) : une interface 100 % Rust
dessinée par la carte graphique, sans navigateur embarqué. Elle utilise le même `core`
que la version terminal. Elle couvre les fichiers, l'arbre (clic droit sur une bulle pour
ses actions), la chronologie, annuler, récupérer / envoyer, et la résolution des conflits
d'une fusion (les deux versions côte à côte, un bouton par décision) :

![La résolution des conflits dans l'application](docs/gui-conflits.png)

… et les versions de n'importe quel fichier suivi : une barre de temps pour voyager de
l'une à l'autre, ce que chacune a changé (ou la comparaison avec une autre), et un bouton
pour y revenir (clic droit sur un fichier de la page Fichiers, ou page « Versions ») :

![Les versions d'un fichier dans l'application](docs/gui-versions.png)

… et la recherche du commit fautif : choisis la dernière version qui marchait, puis
réponds « ça marche » ou « c'est cassé » à chaque version proposée, ou laisse rewind
lancer ta commande de test sur chacune :

![La recherche du commit fautif dans l'application](docs/gui-commit-fautif.png)

… et l'assemblage de deux versions qui n'ont jamais coexisté, dans une branche d'essai
(aperçu calculé dès que les deux versions sont choisies) :

![L'assemblage de deux versions dans l'application](docs/gui-assembler.png)

La page Chronologie a quatre onglets, comme dans le terminal : les actions rewind,
l'historique Git (pour retrouver un commit « perdu »), les sauvegardes automatiques
(reprendre tout le dossier ou un seul fichier) et la corbeille des branches supprimées
(recréer la branche, reprendre ses fichiers, ou la garder au-delà de 7 jours) :

![L'historique Git dans l'application](docs/gui-historique.png)

Le rebase se lance d'un clic droit sur une branche (« Rebaser la branche actuelle
dessus »), après un aperçu des commits rejoués. Toutes les actions restent annulables.
Options : `rewind-gui <dossier>`, `--bac-a-sable`, `--page arbre`.

### Essayer sans risque : le bac à sable

```bash
rewind --bac-a-sable
```

rewind crée un faux projet (une petite boutique en ligne) dans le dossier temporaire
et s'ouvre dessus. Il contient une situation à essayer pour chaque fonctionnalité :
du travail en cours, des branches à fusionner (dont une en conflit), un commit qui
casse le calcul du panier, et un commit « perdu » à retrouver. Son `LISEZ-MOI.md`
guide pas à pas.

Sans installer, depuis le dossier de rewind : `cargo run -p rewind -- <dossier>` ou
`cargo run -p rewind -- --bac-a-sable`.

## Utilisation

rewind s'utilise au clavier **ou à la souris** : chaque raccourci affiché est un bouton,
les fichiers, lignes, onglets, menus et boutons des fenêtres se cliquent (un premier clic
choisit, un second agit), la molette fait défiler, et le clic droit ouvre le menu d'une
branche dans l'arbre.

| Touche | Action |
|---|---|
| `↑` `↓` / `⇥` | Choisir un fichier / changer de panneau |
| `espace` | Indexer le fichier, ou le retirer du commit |
| `a` | Tout indexer |
| `c` | Commit |
| `v` | Versions du fichier choisi : `←` `→` pour voyager, `Entrée` pour y revenir |
| `u` | Annuler la dernière action (encore `u` : la rétablir) |
| `t` | Chronologie ; `⇥` passe aux onglets historique Git, sauvegardes auto et corbeille |
| `b` | Arbre des branches ; `Entrée` ou clic droit ouvre le menu d'une branche : aller dessus, créer, renommer, supprimer, fusionner, rebaser, assembler des versions, trouver le commit qui a cassé… |
| `o` / `n` / `a` | Pendant la recherche du commit fautif : ça marche / c'est cassé / mode automatique (`Échap` abandonne) |
| `f` / `p` / `P` | Actualiser le distant / récupérer (pull) / envoyer (push) |
| `m` / `l` / `e` / `t` | Pendant une fusion avec conflits : garder ma version / la leur / ma correction ; terminer (`Échap` abandonne) |
| `o` | Ouvrir un autre dépôt (récents, bac à sable, ou un chemin) |
| `q` | Quitter |

## Comment ça marche

### Les snapshots

Avant chaque action, rewind prend un **snapshot** : il photographie HEAD, les
branches locales, l'index et tout le dossier de travail (fichiers non suivis
compris), **sans toucher aux fichiers**. Tout est stocké en objets Git ordinaires,
dans un commit caché :

```text
refs/rewind/snapshots/<id>
  └─ commit « snapshot »   (arbre = dossier de travail, message = métadonnées)
       ├─ parent : commit « index »   (arbre = index)
       ├─ parent : ancien HEAD
       └─ parents : le dernier commit de chaque branche locale
```

Les parents gardent ces commits en vie : tant que le snapshot existe, Git ne peut
pas effacer le travail d'une branche supprimée. Annuler, c'est restaurer le snapshot
pris juste avant l'action ; et comme la restauration est elle-même une action
protégée, on peut toujours revenir au présent.

L'arbre du dossier de travail est calculé sur une **copie temporaire de l'index**
(`GIT_INDEX_FILE`) : le vrai index de l'utilisateur n'est jamais modifié.

### Les ombres (mémoire locale)

Pendant que rewind est ouvert, il sauvegarde toutes les 30 secondes le dossier de
travail de la branche actuelle, **seulement s'il y a du travail non commité et
qu'il a changé**. Chaque sauvegarde est un commit caché, rattaché à la précédente :

```text
main ──●──●
           \
f1          ●────────●             ← vrais commits
             \        \
ombre de f1   ○──○──○──○──○──○     ← sauvegardes automatiques
```

L'ombre vit dans `refs/rewind/shadow/<branche>`, jamais dans une vraie branche :
elle n'encombre pas la liste des branches et ne part pas avec un push. Quand une
branche est supprimée, son ombre passe 7 jours dans `refs/rewind/trash/`, sauf si
on choisit de la garder.

### L'aperçu d'une fusion

`git merge-tree --write-tree` fait la fusion **en mémoire** : il calcule le résultat et
les conflits sans toucher au dossier, à l'index ni aux branches. rewind s'en sert pour
tout montrer avant d'agir. Si les seuls conflits sont des différences d'espaces, il
refait la simulation en les ignorant (`-X ignore-space-change`).

### La recherche du commit fautif

On connaît une version qui marchait et la version actuelle, qui ne marche plus.
Plutôt que d'essayer les commits un par un, rewind teste celui du milieu : selon la
réponse, le coupable est dans la moitié plus ancienne ou plus récente. Chaque essai
divise le nombre de suspects par deux : 100 commits demandent environ 7 essais.

L'algorithme est écrit dans rewind ([`core/src/bisect.rs`](core/src/bisect.rs)) plutôt
que délégué à `git bisect`, pour garder la main sur la sécurité : tout doit être commité
avant de commencer, les autres actions sont bloquées pendant la recherche, et on
revient toujours au point de départ, même après avoir fermé rewind.

### La filiation des branches

Git ne sait pas qu'une branche est « née » d'une autre. rewind note cette filiation
quand il crée une branche, et la déduit sinon de la trace « Created from » du reflog.
C'est ce qui permet de dessiner la carte du projet.

### Ce qui n'est pas annulable

- **Un push** : d'autres personnes ont pu récupérer les commits envoyés. rewind
  affiche un aperçu et le dit clairement avant de confirmer. Ensuite, annuler un
  commit déjà envoyé le ferait seulement disparaître de chez toi : rewind le refuse
  et propose de le **défaire par un nouveau commit inverse** (revert), qu'il suffit
  d'envoyer. Ce revert est lui-même annulable.
- **Les fichiers ignorés** par `.gitignore` ne sont pas sauvegardés.

Les snapshots restent **locaux** : un `git push` normal n'envoie pas `refs/rewind/`.
Ils peuvent contenir le contenu de tes fichiers non commités, secrets compris. Il en
va de même pour la copie hors du dépôt, qui reste sur ton ordinateur, dans ton
dossier utilisateur.

## Architecture

```text
rewind/
├── core/   toute la logique Git, sans affichage (crate rewind-core)
├── tui/    l'interface dans le terminal (Ratatui), qui appelle core
└── gui/    l'application graphique (egui), qui appelle le même core
```

rewind pilote le programme `git` installé plutôt qu'une bibliothèque : le
comportement est celui que l'utilisateur connaît, et l'authentification est gérée
par Git. Le `core` ne sait rien de l'affichage : le terminal et l'application
graphique s'y branchent tous les deux.

## Tests

```bash
cargo test --workspace
```

Les tests du `core` créent de **vrais dépôts temporaires**, et même un dépôt distant
avec deux clones qui jouent deux développeurs, Alice et Bob. Ceux de l'interface
dessinent le HUD dans un terminal virtuel et vérifient l'écran, clavier et souris
compris.

### Régénérer la démo

```bash
cargo test -p rewind -- --ignored generer_la_demo
```

Le scénario est dans [`tui/src/demo.rs`](tui/src/demo.rs) ; il écrit `docs/demo.svg`.

## Feuille de route

- **V1** ✅ HUD, actions annulables, chronologie, récupération, arbre des branches, pull et push
- **V1.5** ✅ Mémoire locale : sauvegardes automatiques du travail jamais commité,
  même rewind fermé (`rewind watch`) et même si le dossier disparaît (copie hors du dépôt)
- **V2** ✅ Voyager dans le temps : recherche du commit qui a cassé quelque chose, merge
  avec aperçu, résolution des conflits, versions d'un fichier, cycle de vie des branches,
  assemblage de versions, rebase annulable
- **HUD cliquable** ✅ (première version)
- **À venir** : notes liées aux fichiers et documentation vivante
- **V3** IA : messages de commit, explications, aide aux conflits
- **V4** ✅ Application graphique (egui), sur le même `core` : elle fait tout ce que fait le terminal

Le détail est dans [`SCOPE.fr.md`](SCOPE.fr.md).

## Licence

[PolyForm Noncommercial 1.0.0](LICENSE) : le code est disponible pour le lire, l'utiliser,
le modifier et le partager, **sans usage commercial**. Le vendre ou l'intégrer dans un
produit payant demande une licence commerciale : contacte l'auteur.
