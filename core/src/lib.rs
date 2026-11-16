//! # rewind-core
//!
//! Toute la logique Git de rewind, sans aucun affichage.
//! L'interface (le crate `tui`) ne fait qu'appeler ce module : ça permettra
//! plus tard de brancher une interface graphique sur le même code.

mod actions;
mod assembly;
mod backup;
mod bisect;
mod branches;
mod conflicts;
mod file_history;
mod git;
mod journal;
mod lifecycle;
mod merge;
mod rebase;
mod recent;
mod recovery;
mod remote;
mod revert;
mod sandbox;
mod shadow;
mod snapshot;
mod status;

// `pub use` rend ces types accessibles directement via `rewind_core::Repo`, etc.
pub use backup::{default_backup_dir, BackupEntry};
pub use bisect::{BisectCulprit, BisectSession, BisectStep};
pub use branches::{Branch, BranchNode, Version};
pub use conflicts::{ConflictFile, ConflictHunk, MergeState, Side};
pub use file_history::{DiffLine, DiffLineKind, FileVersion};
pub use git::{GitError, Repo};
pub use journal::JournalEntry;
pub use lifecycle::ArchivedBranch;
pub use merge::{MergeKind, MergePreview};
pub use rebase::RebasePreview;
pub use recent::{RecentRepos, MAX_RECENTS};
pub use recovery::GitHistoryEntry;
pub use remote::PushPreview;
pub use revert::RevertPreview;
pub use sandbox::{create_sandbox, SANDBOX_TEST_COMMAND};
pub use shadow::{ShadowSave, TrashEntry, TRASH_DAYS};
pub use snapshot::{RestorePreview, Snapshot};
pub use status::{BranchInfo, Change, EntryKind, FileEntry, RepoStatus};
