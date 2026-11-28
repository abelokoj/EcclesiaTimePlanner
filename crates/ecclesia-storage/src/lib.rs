//! Encrypted local storage engine backed by SQLCipher 4 and sharded Loro CRDT (Phase 1).

/// Logical CRDT shard categories stored inside the encrypted local vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShardKind {
    /// Areas, projects, tags, perspectives, presets, and workspace preferences.
    Catalog,
    /// Active open tasks, subtasks, checklists, and recurrence rules.
    ActiveTasks,
    /// Tiny fast-lane shard for live running timer anchors and alarm acknowledgements.
    ClocksLive,
    /// Habit definitions and fixed-period challenges.
    Habits,
}
