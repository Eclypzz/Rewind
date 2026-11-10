//! # rewind-core
//!
//! Toute la logique Git de rewind, sans aucun affichage.
//! L'interface (le crate `tui`) ne fait qu'appeler ce module : ça permettra
//! plus tard de brancher une interface graphique sur le même code.

mod actions;
mod bisect;
mod branches;
mod git;
mod journal;
mod merge;
mod recovery;
mod remote;
mod shadow;
mod snapshot;
mod status;

// `pub use` rend ces types accessibles directement via `rewind_core::Repo`, etc.
pub use bisect::{BisectCulprit, BisectSession, BisectStep};
pub use branches::{Branch, BranchNode, Version};
pub use git::{GitError, Repo};
pub use journal::JournalEntry;
pub use merge::{MergeKind, MergePreview};
pub use recovery::GitHistoryEntry;
pub use remote::PushPreview;
pub use shadow::{ShadowSave, TrashEntry, TRASH_DAYS};
pub use snapshot::{RestorePreview, Snapshot};
pub use status::{BranchInfo, Change, EntryKind, FileEntry, RepoStatus};
