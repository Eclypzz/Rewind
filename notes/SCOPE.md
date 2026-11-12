# rewind-notes — Périmètre du projet

> Document de référence de **rewind-notes**, un outil à part construit sur rewind.
> Toute idée est comparée à ce périmètre : elle entre dans l'étape en cours, ou elle
> attend une étape suivante. Rédigé le 12/11/2026, avant toute ligne de code.

## Vision

**Une documentation vivante, à la fois technique et fonctionnelle.**

Une documentation ment dès que le code change sans elle : « les sauvegardes restent
7 jours », alors que le code dit maintenant 10. rewind-notes attache les notes au code
et les garde vraies. Une même note mêle :

- le **fonctionnel** : ce que fait la fonctionnalité, pour qui, avec quelles règles
  (« une branche supprimée garde ses sauvegardes 7 jours ») ;
- le **technique** : où c'est dans le code, comment ça marche, quoi surveiller.

Les deux citent les **mêmes faits** du code : la règle métier et son implémentation ne
peuvent plus diverger. Le résultat doit être pratique pour le développeur et assez
soigné pour être montré tel quel (à un collègue, un responsable, un client).

Pour y arriver, rewind-notes garde les notes synchronisées avec le code :

1. **Du code vers la note** : une valeur citée dans une note (une durée, une limite, un
   nom) suit automatiquement le code. Quand le code change, la note change.
2. **De la note vers le code** : modifier cette valeur dans la note **propose** la
   modification du code, avec un aperçu, et elle reste annulable.
3. **Le reste du texte** : quand le code d'une note change, la note est signalée
   « à relire », avec ce qui a changé depuis qu'elle a été écrite.

rewind montre le *quand* et le *comment ça a changé* ; rewind-notes garde le
*pourquoi* et le *comment s'en servir*.

## Règle d'or (héritée de rewind)

**Aucune action de rewind-notes ne doit pouvoir faire perdre du travail.**

- Une note ne modifie **jamais** le code en silence : toute modification du code passe
  par un aperçu, une confirmation, et un snapshot rewind (annulable avec `u`).
- Une modification automatique de note (étape N2) ne touche que les **valeurs vivantes**
  `{{…}}`, jamais le texte écrit par l'humain.

## Utilisateurs cibles

- Le développeur qui transmet un projet (à un collègue, à son « moi » de dans six mois).
- L'équipe qui veut une documentation relue en revue de code, comme le code.
- Plus tard (N5) : celui qui présente une fonctionnalité à un client.

---

## Analyse de l'existant (novembre 2026)

| Approche | Exemples | Sens | Limite |
|----------|----------|------|--------|
| Documentation couplée au code | **Swimm** (Auto-sync) | code → doc | Suit des extraits, noms et valeurs ; un changement important marque la doc « périmée » et demande une validation humaine. Bloquer les fusions quand la doc est en retard agace les développeurs. |
| Agents IA sur les pull requests | Code-to-Docs (Red Hat), prdoc, DeepDocs, Promptless | code → doc | Propositions rédigées par une IA, presque toujours relues par un humain ; pas de garantie, pas de lien précis avec une valeur du code. |
| Programmation lettrée | Org-mode (`org-babel-detangle`) | doc ↔ code | Le retour du code vers le document est décrit comme rudimentaire ; la synchronisation dans les deux sens n'existe qu'à l'état de proposition. |
| Documentation générée | rustdoc, Doxygen, OpenAPI | code → doc | Le texte vit *dans* le code ; rien ne relie une phrase libre à une valeur. |

**La place libre** : une synchronisation **dans les deux sens**, **fiable** (sans IA)
sur des **faits précis** du code (constantes, limites, valeurs de configuration), avec
la garantie d'annulation de rewind.

---

## Concepts

| Terme | Définition |
|-------|------------|
| **Note** | Un fichier Markdown écrit par l'humain, rangé dans le dépôt (`docs/notes/`). |
| **Ancre** | Ce à quoi la note est attachée : un fichier, ou un **symbole** (une fonction, un type, une constante), retrouvé par son nom plutôt que par ses numéros de ligne. |
| **Empreinte** | L'empreinte du code ancré au moment où la note a été relue. Si le code change, l'empreinte ne correspond plus : la note est « à relire ». |
| **Fait** | Une valeur précise du code, citée dans une note : `{{TRASH_DAYS}}`. |
| **Fait littéral** | Un fait qui est une valeur écrite telle quelle dans le code : `const TRASH_DAYS: u64 = 7;`. Synchronisable dans les deux sens. |
| **Fait implicite** | Une règle cachée dans la logique : `if age > 120`, `x.clamp(0, 100)`. Détectable, mais trop ambigu pour être modifié automatiquement. |

Exemple de note :

```markdown
---
ancres:
  - core/src/shadow.rs#sweep_shadows
empreinte: 3f9a…   # écrite par rewind-notes, pas par l'humain
---

# La corbeille des ombres

Quand une branche est supprimée ou fusionnée, son ombre reste
{{core/src/shadow.rs#TRASH_DAYS}} jours en corbeille, puis elle est effacée,
sauf si on a choisi de la garder.
```

Affichée par rewind-notes : « … son ombre reste **7** jours en corbeille… ».
Forme courte `{{TRASH_DAYS}}` acceptée si le nom est unique dans le projet.

### Deux vues : la source et le rendu

Comme un fichier XML qu'on lit brut ou mis en forme, chaque note a **deux onglets** :

| Onglet | Ce qu'on y voit | Pour qui |
|--------|-----------------|----------|
| **Rendu** (par défaut) | La note mise en forme : titres, listes, tableaux, les faits remplacés par leur valeur actuelle (mise en évidence, avec un lien vers le code au survol), un bandeau « à relire » si le code a changé | Tout le monde : lecture, présentation |
| **Source** | Le Markdown brut avec ses `{{…}}` et son en-tête (ancres), pour écrire et corriger | Celui qui rédige |

Le fichier sur le disque est toujours la source : lisible et modifiable dans n'importe
quel éditeur, et relu en revue de code comme le reste. Le rendu n'est jamais enregistré
à sa place (il se recalcule à chaque affichage).

### Fonctionnel et technique dans une même note

Une note peut séparer ses deux faces par des titres conventionnels, que le rendu
présente comme deux parties distinctes :

```markdown
## Fonctionnel
Une branche supprimée garde ses sauvegardes {{TRASH_DAYS}} jours, puis elles
sont effacées, sauf si on choisit de les garder.

## Technique
`sweep_shadows` déplace l'ombre vers `refs/rewind/trash/` ; le délai est
`TRASH_DAYS` (core/src/shadow.rs).
```

Les deux parties sont facultatives : une note peut n'être que fonctionnelle ou que
technique.

---

## Forme du produit

- **Une crate à part**, `notes/` (`rewind-notes`), dans le même dépôt que rewind.
  Elle n'utilise que l'**API publique** de `rewind-core` : historique d'un fichier,
  snapshots, annulation. `core` n'apprend rien des notes.
- **Deux façons de s'en servir** :
  - un petit binaire `rewind-notes` : `liste`, `verifie` (les notes à relire),
    `affiche <note>` (avec les valeurs à jour), `relue <note>` (met à jour l'empreinte) ;
  - un panneau « Notes » dans le HUD et dans l'application, derrière une *feature*
    Cargo `notes` : rewind marche exactement pareil sans.
- **Stockage (décidé le 13/11/2026)** : des fichiers Markdown dans un dossier
  **visible** du dépôt, `docs/notes/`, partagés par Git et relus en revue de code, à
  côté du reste de la documentation. Écartés : un dossier caché (`.notes/`), et une
  référence Git cachée (invisible, difficile à partager et à relire).
- **Langage analysé d'abord** : Rust, avec la crate `syn` (l'analyseur du langage Rust
  écrit en Rust, fiable). Premier terrain : **documenter rewind avec ses propres
  notes**. D'autres langages ensuite (tree-sitter), après la N4.

### Prérequis côté rewind-core

- Une action publique et annulable « remplacer un passage d'un fichier » (aujourd'hui
  `perform` est interne à `core`) : par exemple `Repo::apply_edit(description, fichier,
  ancien, nouveau)`, avec aperçu. C'est la seule évolution demandée à `core`.

---

## Étapes

### N1 — Notes ancrées et notes à relire

| Domaine | Fonctionnalités |
|---------|-----------------|
| Écrire | Créer une note attachée à un fichier ou à un symbole ; la rédaction se fait dans son éditeur habituel ou dans l'onglet Source |
| Lire | Onglet **Rendu** (Markdown mis en forme, parties Fonctionnel et Technique) et onglet **Source** (le fichier brut) |
| Ancrer | Retrouver le symbole par son nom, même s'il a bougé dans le fichier ; suivre les renommages de fichiers (`git log --follow`) |
| Vérifier | Empreinte du code ancré (insensible aux espaces et aux commentaires) : note « à jour » ou « à relire » |
| Comprendre | Pour une note à relire : ce qui a changé dans le code depuis la dernière relecture (diff) et dans quels commits |
| Valider | « Relue » : l'empreinte est mise à jour |

**Critères de réussite** :
1. Une note ancrée à une fonction reste « à jour » quand on ajoute du code ailleurs
   dans le fichier, ou qu'on reformate la fonction.
2. Elle passe « à relire » quand le corps de la fonction change, et le diff montré est
   exactement ce changement.
3. Le fichier est renommé : la note suit.

### N2 — Faits vivants, du code vers la note

| Domaine | Fonctionnalités |
|---------|-----------------|
| Citer | `{{chemin#NOM}}` ou `{{NOM}}` : constantes et `static` Rust (nombres, textes, booléens), clés de fichiers TOML / JSON |
| Afficher | Dans l'onglet Rendu, chaque fait est remplacé par sa valeur actuelle, mise en évidence, avec au survol l'endroit du code d'où elle vient ; l'onglet Source garde `{{…}}` |
| Suivre | Quand une valeur change, l'affichage suit sans rien réécrire ; la note n'est pas marquée « à relire » pour un simple changement de valeur citée |
| Signaler | Un fait introuvable (constante supprimée ou renommée) est signalé clairement |

**Critères de réussite** :
1. `TRASH_DAYS` passe de 7 à 10 dans le code : la note affiche 10, sans intervention.
2. `TRASH_DAYS` est renommée : la note signale le fait introuvable et propose le
   nouveau nom s'il est évident (même fichier, même valeur).

### N3 — De la note vers le code (faits littéraux)

| Domaine | Fonctionnalités |
|---------|-----------------|
| Modifier | Changer la valeur d'un fait littéral depuis la note (panneau Notes ou `rewind-notes`) |
| Aperçu | Le fichier et la ligne qui vont changer, avant / après, et les autres notes qui citent ce fait |
| Agir | Modification via rewind : snapshot, journal, annulable avec `u` |
| Vérifier | Proposer de lancer les tests après la modification |

**Critères de réussite** :
1. Passer de 7 à 10 jours depuis la note modifie `const TRASH_DAYS: u64 = 7;` en `10`,
   et rien d'autre.
2. `u` remet 7.
3. Une valeur invalide pour le type (`"dix"` pour un `u64`) est refusée avant de toucher
   au code.

### N4 — Faits implicites (avec l'IA de la V3 de rewind)

- Reconnaître des bornes cachées dans la logique (`if x > 100`, `clamp`, validations)
  et les relier aux phrases des notes qui en parlent.
- Quand le code change : **signaler l'écart et proposer** une reformulation de la note,
  ou, dans l'autre sens, une modification du code, toujours avec aperçu et annulation.
- Jamais d'application automatique : une proposition se valide.

### N5 — Documentation vivante et présentation (plus tard)

- Manuel construit à partir des notes et de l'arborescence du code.
- **Fiche d'une fonctionnalité** (une branche de l'arbre de rewind) : ses notes, ses
  versions, l'état de ses tests et sa démo générée par le code (comme `docs/demo.svg`),
  exportable en page pour la présenter à un client.

---

## Hors périmètre (volontairement)

- Toute modification du code **sans aperçu ni confirmation**.
- Réécrire automatiquement le texte libre d'une note (seules les valeurs `{{…}}` sont
  vivantes ; le reste est seulement signalé « à relire »).
- Bloquer un commit ou une fusion parce qu'une note est à relire : c'est un
  avertissement, et un contrôle optionnel en CI (`rewind-notes verifie`). Leçon de
  Swimm : bloquer par défaut agace les développeurs.
- Édition collaborative en temps réel, hébergement web des notes.
- Langages autres que Rust avant la fin de la N4.
- Notes sur des fichiers binaires (images, PDF).

## Risques et limites assumées

- **Faux « à relire »** : un simple reformatage changerait l'empreinte. Réponse :
  empreinte calculée sur le code normalisé (sans espaces ni commentaires).
- **Ancres perdues** : un symbole renommé ou déplacé dans un autre fichier. Réponse :
  le signaler et proposer une nouvelle ancre, sans deviner en silence.
- **Valeurs calculées** : `const JOURS: u64 = 7 * 24;` n'est pas un fait littéral. En
  N2 on affiche la valeur si elle est simple à évaluer ; en N3 on refuse de la modifier.
- **Notes publiques** : rangées dans le dépôt, elles sont visibles par tous ceux qui
  ont accès au code (pas de secrets dans les notes).
- **Taille du projet** : c'est presque un second produit. On avance étape par étape,
  et la N1 doit être utile à elle seule.

## Décisions prises

- **13/11/2026** : dossier visible `docs/notes/` ; deux onglets Rendu / Source (comme
  un XML brut et mis en forme) ; une documentation vivante qui mêle fonctionnel et
  technique.

## Questions ouvertes (à trancher au démarrage)

1. L'empreinte : dans l'en-tête de la note (simple, mais modifie le fichier à chaque
   relecture) ou dans un fichier à part (`docs/notes/.empreintes`) ?
2. Le nom définitif de l'outil : `rewind-notes` en attendant (décision reportée).

## Feuille de route

- **N1** : notes ancrées et notes à relire.
- **N2** : faits vivants, du code vers la note.
- **N3** : de la note vers le code, pour les faits littéraux (demande `apply_edit` dans
  `rewind-core`).
- **N4** : faits implicites, avec l'IA (en même temps que la V3 de rewind).
- **N5** : documentation vivante, fiche de fonctionnalité, présentation client.

## Sources de l'analyse de l'existant

- [Swimm — Keep docs up to date](https://docs.swimm.io/ide-integrations/vs-code/ide-plugins-vscode-keep-docs-up-to-date),
  [Continuous Documentation](https://docs.swimm.io/new-to-swimm/continuous-documentation),
  [interview d'Omer Rosenbaum](https://www.console.dev/interviews/swimm-omer-rosenbaum)
- [Red Hat — Code-to-Docs (avril 2026)](https://developers.redhat.com/articles/2026/04/21/ai-powered-documentation-updates-code-diff-docs-pr-one-comment),
  [prdoc](https://pypi.org/project/prdocc/),
  [Mautic et Promptless](https://mautic.org/?p=26025)
- [Org-mode — Eric Schulte sur le detangle](https://list.orgmode.org/87mxkcrzk7.fsf@gmail.com/),
  [proposition ob-tangle-sync](https://list.orgmode.org/CAHHeYzJ6koLOr9=K82bjGX3fo6RHRJcvgdhJ6Ym08uPavuXnXQ@mail.gmail.com/)
