//! Sharded Loro CRDT document manager with deterministic offline merge semantics.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use loro::{ExportMode, LoroDoc, LoroValue, ToJson, VersionVector};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::error::StorageError;

/// Root Loro map container key used inside every shard document.
const ROOT_ENTRIES_MAP: &str = "entries";

/// Logical CRDT shard categories stored inside the encrypted local vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
    /// Monthly archive shard for completed tasks and historical records (`year`, `month 1..=12`).
    Archive(i32, u8),
    /// Monthly calendar and time-block shard (`year`, `month 1..=12`).
    CalBlocks(i32, u8),
}

impl ShardKind {
    /// Constructs a validated monthly [`ShardKind::Archive`] shard.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::InvalidMonth`] if `month` is outside `1..=12`.
    pub const fn archive(year: i32, month: u8) -> Result<Self, StorageError> {
        if month < 1 || month > 12 {
            return Err(StorageError::InvalidMonth(month));
        }
        Ok(Self::Archive(year, month))
    }

    /// Constructs a validated monthly [`ShardKind::CalBlocks`] shard.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::InvalidMonth`] if `month` is outside `1..=12`.
    pub const fn cal_blocks(year: i32, month: u8) -> Result<Self, StorageError> {
        if month < 1 || month > 12 {
            return Err(StorageError::InvalidMonth(month));
        }
        Ok(Self::CalBlocks(year, month))
    }

    /// Returns the deterministic canonical shard identifier (e.g., `"clocks_live"`, `"archive/2026-11"`).
    #[must_use]
    pub fn shard_id(self) -> String {
        match self {
            Self::Catalog => "catalog".to_owned(),
            Self::ActiveTasks => "active_tasks".to_owned(),
            Self::ClocksLive => "clocks_live".to_owned(),
            Self::Habits => "habits".to_owned(),
            Self::Archive(year, month) => format!("archive/{year:04}-{month:02}"),
            Self::CalBlocks(year, month) => format!("cal_blocks/{year:04}-{month:02}"),
        }
    }
}

impl fmt::Display for ShardKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shard_id())
    }
}

impl FromStr for ShardKind {
    type Err = StorageError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "catalog" => Ok(Self::Catalog),
            "active_tasks" => Ok(Self::ActiveTasks),
            "clocks_live" => Ok(Self::ClocksLive),
            "habits" => Ok(Self::Habits),
            other => {
                if let Some(rest) = other.strip_prefix("archive/") {
                    let (year, month) = parse_year_month(rest, other)?;
                    return Self::archive(year, month);
                }
                if let Some(rest) = other.strip_prefix("cal_blocks/") {
                    let (year, month) = parse_year_month(rest, other)?;
                    return Self::cal_blocks(year, month);
                }
                Err(StorageError::InvalidShard(other.to_owned()))
            }
        }
    }
}

fn parse_year_month(ym: &str, full: &str) -> Result<(i32, u8), StorageError> {
    let Some((year_str, month_str)) = ym.rsplit_once('-') else {
        return Err(StorageError::InvalidShard(full.to_owned()));
    };
    let year: i32 = year_str
        .parse()
        .map_err(|_| StorageError::InvalidShard(full.to_owned()))?;
    let month: u8 = month_str
        .parse()
        .map_err(|_| StorageError::InvalidShard(full.to_owned()))?;
    if !(1..=12).contains(&month) {
        return Err(StorageError::InvalidMonth(month));
    }
    Ok((year, month))
}

/// Manages lazily loaded, sharded [`LoroDoc`] CRDT instances for an unlocked vault.
///
/// Uses a `BTreeMap` so shard enumeration, serialization, and key listings are deterministic.
pub struct ShardManager {
    shards: BTreeMap<ShardKind, LoroDoc>,
    dirty: BTreeSet<ShardKind>,
    peer_id: Option<u64>,
}

impl fmt::Debug for ShardManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShardManager")
            .field("loaded_shards", &self.shards.keys().collect::<Vec<_>>())
            .field("dirty_count", &self.dirty.len())
            .field("peer_id", &self.peer_id)
            .finish()
    }
}

impl Default for ShardManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ShardManager {
    /// Creates an empty [`ShardManager`] whose documents use random Loro peer IDs.
    #[must_use]
    pub fn new() -> Self {
        Self {
            shards: BTreeMap::new(),
            dirty: BTreeSet::new(),
            peer_id: None,
        }
    }

    /// Creates a [`ShardManager`] assigning an explicit Loro `peer_id` to every shard document.
    #[must_use]
    pub fn with_peer_id(peer_id: u64) -> Self {
        Self {
            shards: BTreeMap::new(),
            dirty: BTreeSet::new(),
            peer_id: Some(peer_id),
        }
    }

    /// Inserts or updates a JSON value under `key` inside `shard`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Crdt`] if Loro fails to apply or commit the mutation.
    pub fn put_json(
        &mut self,
        shard: ShardKind,
        key: &str,
        value: &JsonValue,
    ) -> Result<(), StorageError> {
        let loro_value = json_to_loro_value(value);
        let doc = self.ensure_shard(shard)?;
        let map = doc.get_map(ROOT_ENTRIES_MAP);
        map.insert(key, loro_value)
            .map_err(|err| StorageError::Crdt(err.to_string()))?;
        doc.commit();
        self.dirty.insert(shard);
        Ok(())
    }

    /// Reads the JSON value stored at `key` inside `shard`, if present.
    #[must_use]
    pub fn get_json(&self, shard: ShardKind, key: &str) -> Option<JsonValue> {
        let doc = self.shards.get(&shard)?;
        let map = doc.get_map(ROOT_ENTRIES_MAP);
        let value = map.get(key)?.get_deep_value();
        Some(value.to_json_value())
    }

    /// Removes `key` from `shard` using CRDT map deletion semantics.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Crdt`] if Loro fails to delete the key.
    pub fn remove_key(&mut self, shard: ShardKind, key: &str) -> Result<(), StorageError> {
        let doc = self.ensure_shard(shard)?;
        let map = doc.get_map(ROOT_ENTRIES_MAP);
        map.delete(key)
            .map_err(|err| StorageError::Crdt(err.to_string()))?;
        doc.commit();
        self.dirty.insert(shard);
        Ok(())
    }

    /// Returns all keys currently present in `shard`, sorted deterministically.
    #[must_use]
    pub fn list_keys(&self, shard: ShardKind) -> Vec<String> {
        let Some(doc) = self.shards.get(&shard) else {
            return Vec::new();
        };
        let mut keys = Vec::new();
        let map = doc.get_map(ROOT_ENTRIES_MAP);
        map.for_each(|k, _| keys.push(k.to_owned()));
        keys.sort();
        keys
    }

    /// Materializes every key-value entry in `shard` into a deterministic `BTreeMap`.
    #[must_use]
    pub fn shard_entries(&self, shard: ShardKind) -> BTreeMap<String, JsonValue> {
        let Some(doc) = self.shards.get(&shard) else {
            return BTreeMap::new();
        };
        let mut out = BTreeMap::new();
        let map = doc.get_map(ROOT_ENTRIES_MAP);
        map.for_each(|k, v| {
            out.insert(k.to_owned(), v.get_deep_value().to_json_value());
        });
        out
    }

    /// Returns the current operation-log [`VersionVector`] for `shard`.
    #[must_use]
    pub fn version(&self, shard: ShardKind) -> VersionVector {
        self.shards
            .get(&shard)
            .map(LoroDoc::oplog_vv)
            .unwrap_or_default()
    }

    /// Exports a full compacted Loro snapshot (`ExportMode::Snapshot`) for `shard`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Crdt`] if Loro encoding fails.
    pub fn export_snapshot(&mut self, shard: ShardKind) -> Result<Vec<u8>, StorageError> {
        let doc = self.ensure_shard(shard)?;
        doc.commit();
        doc.export(ExportMode::Snapshot)
            .map_err(|err| StorageError::Crdt(err.to_string()))
    }

    /// Exports incremental Loro CRDT updates strictly after `version` for `shard`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Crdt`] if Loro encoding fails.
    pub fn export_updates_since(
        &mut self,
        shard: ShardKind,
        version: &VersionVector,
    ) -> Result<Vec<u8>, StorageError> {
        let doc = self.ensure_shard(shard)?;
        doc.commit();
        doc.export(ExportMode::updates(version))
            .map_err(|err| StorageError::Crdt(err.to_string()))
    }

    /// Imports a Loro snapshot or incremental update blob into `shard`, merging deterministically.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Crdt`] if `bytes` is corrupt or cannot be imported.
    pub fn import_bytes(&mut self, shard: ShardKind, bytes: &[u8]) -> Result<(), StorageError> {
        let doc = self.ensure_shard(shard)?;
        doc.import(bytes)
            .map_err(|err| StorageError::Crdt(err.to_string()))?;
        self.dirty.insert(shard);
        Ok(())
    }

    /// Imports persisted shard bytes during vault open without marking the shard dirty.
    pub(crate) fn hydrate_bytes(
        &mut self,
        shard: ShardKind,
        bytes: &[u8],
    ) -> Result<(), StorageError> {
        let doc = self.ensure_shard(shard)?;
        doc.import(bytes)
            .map_err(|err| StorageError::Crdt(err.to_string()))?;
        Ok(())
    }

    /// Returns all currently loaded shards in deterministic order.
    #[must_use]
    pub fn loaded_shards(&self) -> Vec<ShardKind> {
        self.shards.keys().copied().collect()
    }

    /// Returns all shards with unpersisted local or imported mutations.
    #[must_use]
    pub fn dirty_shards(&self) -> Vec<ShardKind> {
        self.dirty.iter().copied().collect()
    }

    /// Returns `true` if any loaded shard has unpersisted mutations.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// Marks `shard` as cleanly persisted.
    pub(crate) fn mark_clean(&mut self, shard: ShardKind) {
        self.dirty.remove(&shard);
    }

    /// Drops every in-memory CRDT document and clears dirty tracking (called on vault lock).
    pub fn clear(&mut self) {
        self.shards.clear();
        self.dirty.clear();
    }

    fn ensure_shard(&mut self, shard: ShardKind) -> Result<&LoroDoc, StorageError> {
        if !self.shards.contains_key(&shard) {
            let doc = LoroDoc::new();
            if let Some(peer_id) = self.peer_id {
                doc.set_peer_id(peer_id)
                    .map_err(|err| StorageError::Crdt(err.to_string()))?;
            }
            self.shards.insert(shard, doc);
        }
        self.shards
            .get(&shard)
            .ok_or_else(|| StorageError::Crdt("shard missing after insertion".to_owned()))
    }
}

fn json_to_loro_value(value: &JsonValue) -> LoroValue {
    match value {
        JsonValue::Null => LoroValue::Null,
        JsonValue::Bool(b) => LoroValue::Bool(*b),
        JsonValue::Number(num) => {
            if let Some(i) = num.as_i64() {
                LoroValue::I64(i)
            } else if let Some(f) = num.as_f64() {
                LoroValue::Double(f)
            } else {
                LoroValue::String(num.to_string().into())
            }
        }
        JsonValue::String(s) => LoroValue::String(s.clone().into()),
        JsonValue::Array(items) => {
            let list: Vec<LoroValue> = items.iter().map(json_to_loro_value).collect();
            LoroValue::List(list.into())
        }
        JsonValue::Object(map) => {
            let mut entries = std::collections::HashMap::with_capacity(map.len());
            for (k, v) in map {
                entries.insert(k.clone(), json_to_loro_value(v));
            }
            LoroValue::Map(entries.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shard_id_round_trips_all_variants() {
        let cases = [
            (ShardKind::Catalog, "catalog"),
            (ShardKind::ActiveTasks, "active_tasks"),
            (ShardKind::ClocksLive, "clocks_live"),
            (ShardKind::Habits, "habits"),
            (ShardKind::archive(2026, 11).unwrap(), "archive/2026-11"),
            (
                ShardKind::cal_blocks(2027, 1).unwrap(),
                "cal_blocks/2027-01",
            ),
        ];

        for (kind, expected_id) in cases {
            assert_eq!(kind.shard_id(), expected_id);
            let parsed: ShardKind = expected_id.parse().unwrap();
            assert_eq!(parsed, kind);
        }
        assert!(ShardKind::archive(2026, 0).is_err());
        assert!(ShardKind::cal_blocks(2026, 13).is_err());
    }

    #[test]
    fn merge_two_devices_converges_deterministically() {
        let mut device_a = ShardManager::with_peer_id(101);
        let mut device_b = ShardManager::with_peer_id(202);

        device_a
            .put_json(
                ShardKind::ActiveTasks,
                "task:1",
                &json!({"title": "Prepare sermon outline", "priority": "P1"}),
            )
            .unwrap();
        let snap_v0 = device_a.export_snapshot(ShardKind::ActiveTasks).unwrap();
        device_b
            .import_bytes(ShardKind::ActiveTasks, &snap_v0)
            .unwrap();

        let base_vv_a = device_a.version(ShardKind::ActiveTasks);
        let base_vv_b = device_b.version(ShardKind::ActiveTasks);

        // Concurrent offline edits on both devices.
        device_a
            .put_json(
                ShardKind::ActiveTasks,
                "task:2",
                &json!({"title": "Edit from desktop"}),
            )
            .unwrap();
        device_a
            .put_json(
                ShardKind::ActiveTasks,
                "task:shared",
                &json!({"owner": "desktop"}),
            )
            .unwrap();

        device_b
            .put_json(
                ShardKind::ActiveTasks,
                "task:3",
                &json!({"title": "Edit from phone"}),
            )
            .unwrap();
        device_b
            .put_json(
                ShardKind::ActiveTasks,
                "task:shared",
                &json!({"owner": "phone"}),
            )
            .unwrap();

        let delta_a = device_a
            .export_updates_since(ShardKind::ActiveTasks, &base_vv_b)
            .unwrap();
        let delta_b = device_b
            .export_updates_since(ShardKind::ActiveTasks, &base_vv_a)
            .unwrap();

        device_a
            .import_bytes(ShardKind::ActiveTasks, &delta_b)
            .unwrap();
        device_b
            .import_bytes(ShardKind::ActiveTasks, &delta_a)
            .unwrap();

        assert_eq!(
            device_a.shard_entries(ShardKind::ActiveTasks),
            device_b.shard_entries(ShardKind::ActiveTasks),
            "concurrent offline edits must converge to identical state"
        );
        assert!(
            device_a
                .get_json(ShardKind::ActiveTasks, "task:2")
                .is_some()
        );
        assert!(
            device_a
                .get_json(ShardKind::ActiveTasks, "task:3")
                .is_some()
        );
    }
}
