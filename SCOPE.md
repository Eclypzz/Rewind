# rewind — Project scope

*English · [Français](SCOPE.fr.md)*

> Reference document. Every new idea is compared with this scope: either it fits the
> current version, or it waits for a later one.

## Vision

**Never be lost in your own project again.**

rewind has two missions:

1. **Simplify Git**: simple actions, and every action can be undone.
2. **Give a bird's-eye view of the project and its lifecycle**: a map of the features
   (branches), their versions, and an easy, visual way back, to quickly find where a
   problem comes from.

Typical example: a student makes a bad commit, or notices after several commits that
some features no longer work. With rewind, they go back on their files safely and
quickly find the cause.

## Golden rule

**No action taken with the tool can ever lose work.**

Before every risky operation, the tool automatically creates a save point (a hidden
Git reference `refs/rewind/...`), without touching the project's files.

## Target user

A beginner or intermediate developer who knows the basics of Git but is afraid of
breaking something.

---

## V1 — In scope

| Area           | Features |
|----------------|----------|
| HUD            | Current branch, modified / staged / untracked files, ahead or behind the remote |
| Actions        | Stage / unstage a file, commit, create / switch / rename / delete a branch, fetch, pull, push |
| Tree           | Map of the branches as a tree (features and sub-features), panel with the versions (commits) of the selected branch, context menu on right-click or from the keyboard |
| Lineage        | rewind records which branch each new branch starts from; for branches created elsewhere, it infers it (reflog, common starting point) |
| Safety         | Preview and confirmation before any risky action, automatic snapshot |
| Timeline       | Readable history of actions (tool + Git reflog), with timestamps |
| Undo           | "Undo the last action" and "Go back to this point" |
| Recovery       | Find a lost commit or a deleted branch |

## V1 — Out of scope (on purpose)

- Merge, rebase, conflict resolution (V1 only reports a conflict in progress): the
  tree menu shows "Merge (V2)" without offering it
- Branch statuses, file history, finding the faulty commit (V2)
- AI (V3)
- Desktop app (V4)
- Submodules, LFS, several repositories open at once
- Authentication handling (left to the installed Git)

## Accepted limits

- **A push can't really be undone**: the tool offers a `revert` (new inverse commit)
  and warns clearly. ✅ (16/11/2026): undo, going back before an action or "go back
  here" are refused if they would remove from a branch commits already on its remote
  branch; the terminal and the app then offer to undo them with an inverse commit
  (preview, undoable). Exception: undoing a fetch from the remote (pull) is still
  allowed (the branch is only behind). A revert that would hit a conflict is refused
  without touching anything.
- **Actions taken outside the tool** are only protected by Git's reflog, without the
  tool's snapshots (answer planned in V1.5).

---

## V1.5 — Local memory

**Goal**: also protect **never-committed** work against actions taken outside rewind
(`git reset --hard`, "resync with base" in another tool, etc.).

### Shadow branches

Each branch has its "shadow", which follows it and saves its progress:

```text
main ──●──●
           \
1           ●────────●             ← real commits
             \        \
shadow of 1   ○──○──○──○──○──○     ← automatic saves
```

| Area            | Features |
|-----------------|----------|
| Storage         | One hidden reference per branch: `refs/rewind/shadow/<branch>`. Never a real branch (doesn't pollute the list, no accidental push, no name collision) |
| Saving          | Automatic commit on the shadow, only if the working folder changed, while the HUD is open (every 30 to 60 s) |
| History         | Saves chained together; when the branch gets a real commit, the shadow attaches to it |
| Restore         | Saves visible in the timeline, with a preview; restore the whole folder or a single file |
| Lifecycle       | Branch deleted or detected as merged → shadow in the trash for 7 days → deletion. "Keep this shadow" option |
| Display         | In the HUD as "1 · ombre" (shadow) |

### Points of attention

- **Merge detection is unreliable** (squash, rebase merge, merge on the server): hence
  the trash rather than an immediate deletion.
- **Ignored files** (`.env`, `node_modules`…): not saved. An exception list may be
  added.
- **Secrets**: saves may contain passwords present in the files. They stay local (a
  normal push doesn't send `refs/rewind/`); to be documented clearly in the README.

### Later (within V1.5)

- **Background mode** `rewind watch`: protection even when the HUD is closed.
- **Storage outside the repository** (`~/.rewind/<project>/`): survives deleting the
  folder or recloning, which shadows stored in `.git` can't.

### V1.5 success criteria

1. Never-committed work overwritten by a `git reset --hard` run outside rewind → recovered
2. A single file restored from a save, without touching the others
3. Shadow following the branch after a real commit
4. Branch deleted → shadow in the trash, still restorable for 7 days

### Status (November 2026)

- ✅ The 4 criteria are covered by tests (`core/tests/shadow.rs`).
- ✅ In the HUD: automatic save every 30 s while rewind is open, "Sauvegardes auto"
  (automatic saves) and "Corbeille" (trash) tabs in the timeline, "· ombre" in the tree
  and the header.
- ✅ **Background mode** (12/11/2026): `rewind watch [folders…]` or
  `rewind watch --recents` saves every 30 s without the HUD, until `Ctrl+C`; a
  repository in error doesn't stop the others. Starting with Windows: a shortcut in
  `shell:startup` (documented, not automated).
- ✅ **Storage outside the repository** (12/11/2026): a copy of the shadows in a bare
  Git repository per project (`<rewind config>/sauvegardes/<project>-<fingerprint>`),
  updated after each save (HUD, app, `rewind watch`). The project is recognised by the
  address of `origin` (otherwise the folder's path). In a recloned repository, the
  missing saves are offered in the trash and imported as kept shadows.
  Limit: two different addresses of the same remote (https and ssh) give two copies.
- ✅ **Merged branch** (12/11/2026): the shadow of a branch merged into its parent also
  goes to the trash (7 days), like that of a deleted branch; the branch itself isn't
  touched. Exception: the current branch keeps its shadow (work may continue on it).
  Detection: the tree's (`merged_into`), which doesn't see merges done on the server
  or by squash (hence the trash rather than a deletion).

**V1.5 is done.**

---

## Technical choices

- **Language**: Rust
- **Interface**: Ratatui (terminal)
- **Driving Git**: calling the installed `git` binary (identical behaviour,
  authentication handled by Git)
- **Platform**: Windows first, code compatible with Linux / macOS
- **Architecture**: strict separation between `core` (Git logic) and `tui` (display)

## V1 success criteria

Scenarios covered by automated tests:

1. Commit then undo → exact return to the previous state
2. Uncommitted changes erased by mistake → recovered
3. Deleted branch → restored
4. Switching branch with work in progress → nothing is lost
5. README with a demo GIF

## Roadmap

- **V1** ✅: HUD, basic actions, timeline and undo, branch tree
- **V1.5** ✅: local memory (shadow branches, automatic saves, trash for deleted or
  merged branches, `rewind watch`, copy outside the repository)
- **V2** ✅: time travel and understanding (details below)
- **V3**: AI (details below)
- **V4** (started, brought forward before V3: a desktop app first): a graphical
  interface plugged into the same `core`, with the project map as a real graph
  (bubbles, curved links). **egui** rather than Tauri: a 100 % Rust interface drawn by
  the graphics card, with no embedded browser (Tauri embeds WebView2, much hungrier for
  memory). First version: files, bubble tree with a right-click menu, timeline, undo,
  pull / push, repository picker, automatic saves; Git runs in the background (the
  window never freezes). Advanced features ported ✅: conflicts, file versions
  (timeline, comparison, going back), faulty commit (manual or automatic), combining
  versions, rebase, and the full timeline (Git history and lost commits, automatic
  saves, branch trash): the app now does everything the terminal does. Smooth
  animations (fades, sliding indicator, bubbles on hover).

  **Memory (measured on 12/11/2026, optimised build, Windows, AMD graphics card):**

  | Variant | Memory (working set) |
  |---------|----------------------|
  | Empty egui window (floor) | 142 MB |
  | rewind-gui, OpenGL rendering (glow, chosen) | 145 MB |
  | rewind-gui, wgpu + Vulkan rendering | 223 MB |
  | rewind-gui, wgpu + DirectX 12 rendering | 300 MB |
  | Without hardware acceleration | doesn't start (no software OpenGL) |

  rewind itself only costs 3 to 4 MB: the rest is the OpenGL driver and egui's
  framework, which can't be shrunk without changing the interface library. glow stays.
- **V3** (AI): postponed until after the desktop app.
- **rewind-notes** (decided on 12/11/2026): notes kept in sync with the code form a
  separate tool, built on `rewind-core`, with its own scope (in French):
  [`notes/SCOPE.md`](notes/SCOPE.md)
- **Clickable HUD** ✅ (first version, November 2026): every displayed shortcut is a
  button (detected on screen: key on a grey background), files, list rows, tabs, menus
  and choices are clickable; mouse wheel everywhere. To be refined with real use.

### V2 — Time travel and understanding

| Area                 | Features |
|----------------------|----------|
| Lifecycle            | Status of each branch in the tree (in progress, merged, abandoned); a merged or deleted branch stays on the map as a light card (name, parent, dates, last commit) |
| File versions        | History of a single file, restoring a single file to a given version, a timeline to scroll through versions |
| Find the cause       | "Find the commit that broke it": visual bisection (`git bisect`), manual ("does it work? yes / no") or automatic (running the tests at each step) |
| Merge                | Merge preview without touching anything (`git merge-tree`), undoable merge from the menu, explanation of conflicts, automatic resolution of false conflicts (whitespace, line endings), offer to run the build or the tests after the merge |
| Combining versions   | Combine feature versions that never coexisted (e.g. F1 v2 + F2 v3) on a **trial branch**, with a preview; the original branches are never touched |
| Diffs                | Differences between two versions of a branch or a file |
| Rebase               | Undoable rebase |

#### V2 status

- ✅ **Find the cause**: bisection written in rewind (not `git bisect`), on the
  branch's commits (first parent). Manual mode (y / n) or automatic (a command: exit
  code 0 = it works). Requires everything to be committed, blocks other actions during
  the search, always comes back to the starting point, and resumes after rewind is
  closed. Started from the current branch's menu in the tree.
- ✅ **Merge with preview**: in-memory simulation (`git merge-tree`): commits brought
  in, files changed, conflicts; up to date / fast-forward / merge; whitespace-only
  conflicts solved automatically (`-X ignore-space-change`); undoable merge; "Merge
  into the current branch…" in the other branches' menu. A merge that would leave real
  conflicts is refused (nothing is touched).
- ✅ **Conflict resolution**: the merge can be started despite conflicts; a resolution
  view showing, for each conflict, "your version" and "their version"; per file: keep
  mine, keep theirs, or "fixed it myself" (refused if markers remain); finish, or abort
  (exact return to the previous state); a finished merge is undone in one go with u.
  The view also opens for a merge started outside rewind, and resumes after closing.
- ✅ **Pull when both sides moved**: it merges the remote (and opens the resolution
  view if there are conflicts).
- ✅ **File versions**: history of a single file (follows renames), timeline
  (●──●──◉), what each version changed (diff), returning the file to a version without
  touching the others (undoable). Key `v` on a file; `c` compares any two versions.
- ✅ **Lifecycle**: "merged into <parent>" in the tree (fast-forward merges included);
  a deleted branch stays on the map as a ghost (merged or abandoned), which can be
  recreated or removed from the map. A branch deleted outside rewind (`git branch -D`)
  is found again through HEAD's reflog.
- ✅ **Combining versions**: "F1 v2 + F2 v3" on a trial branch attached to F1, with a
  preview; original branches untouched; undoable in one go; conflicts → resolution.
- ✅ **Undoable rebase**: preview (replayed commits, likely conflicts, commits already
  pushed); a rebase that would stop on a conflict is refused without touching anything.

**Accepted limits of V2**:
- Faulty commit search: on the branch's "main" commits (first parent).
- Rebase: no commit-by-commit conflict resolution (a merge is offered instead).
- Combining: Git combines the text; checking that everything works together is up to
  the tests (and AI help in V3).

**V2 is done.**

### rewind-notes

Notes linked to the code and living documentation have become a separate tool, built
on `rewind-core`: scope, analysis of existing tools and steps N1 to N5 in
[`notes/SCOPE.md`](notes/SCOPE.md) (in French). The only change it needs from rewind
is a public, undoable action to edit a passage of a file (`apply_edit`).

### V3 — AI

- Commit messages generated from the changes
- "Explain it to me": what happened, a Git error, a conflict, in plain language
- Help resolving conflicts
- **Smart combining**: when combined versions don't build or don't pass the tests
  (semantic conflict), the AI suggests a fix and explains it. Everything stays on the
  trial branch; nothing is guaranteed, but everything is checked and reversible.
