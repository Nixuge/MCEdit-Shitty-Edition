use ahash::{AHashMap, AHashSet};
use directories::ProjectDirs;
use mcedit_core::PlayerData;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

type CompletedQueue = Arc<Mutex<Vec<(String, Option<String>)>>>;

/// Persistent disk-cached, non-blocking Mojang UUID → username resolver.
pub struct UuidNameResolver {
    /// Cached lookup results: `Some(name)` if resolved, `None` if Mojang returned 204/404.
    cache: AHashMap<String, Option<String>>,
    /// UUIDs currently queued or being fetched on background threads.
    in_flight: AHashSet<String>,
    /// Shared queue of completed `(uuid, Option<name>)` results from worker threads.
    completed: CompletedQueue,
}

impl Default for UuidNameResolver {
    fn default() -> Self {
        Self::load()
    }
}

impl UuidNameResolver {
    fn cache_path() -> Option<PathBuf> {
        ProjectDirs::from("net", "mcedit-unified", "mcedit-rs")
            .map(|p| p.data_local_dir().join("uuid_names.json"))
    }

    pub fn load() -> Self {
        let mut cache = AHashMap::new();
        if let Some(path) = Self::cache_path()
            && let Ok(text) = fs::read_to_string(&path)
            && let Ok(map) = serde_json::from_str::<BTreeMap<String, Option<String>>>(&text)
        {
            for (k, v) in map {
                cache.insert(k.to_ascii_lowercase(), v);
            }
        }
        Self {
            cache,
            in_flight: AHashSet::new(),
            completed: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn save_cache(&self) {
        let Some(path) = Self::cache_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let ordered: BTreeMap<String, Option<String>> = self
            .cache
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if let Ok(text) = serde_json::to_string_pretty(&ordered) {
            let _ = fs::write(&path, text);
        }
    }

    pub fn is_busy(&self) -> bool {
        !self.in_flight.is_empty()
    }

    /// Applies any cached names immediately and spawns background Mojang API lookups for
    /// any uncached player UUIDs.
    pub fn resolve_players(&mut self, players: &mut [PlayerData]) {
        self.apply_cached_to_players(players);

        let mut to_fetch = Vec::new();
        for p in players.iter() {
            if let Some(uuid) = p.uuid_string() {
                let key = uuid.to_ascii_lowercase();
                if !self.cache.contains_key(&key) && self.in_flight.insert(key.clone()) {
                    to_fetch.push(key);
                }
            }
        }
        if to_fetch.is_empty() {
            return;
        }

        let completed = self.completed.clone();
        std::thread::spawn(move || {
            for uuid in to_fetch {
                match mcedit_render::resolve_uuid_username(&uuid) {
                    Ok(name_opt) => {
                        completed.lock().push((uuid, name_opt));
                    }
                    Err(e) => {
                        tracing::debug!("UUID lookup failed for {uuid}: {e}");
                        // Don't poison disk cache on transient offline errors; send None?
                        // Actually mark finished in-flight without caching on network error!
                        completed.lock().push((uuid, Some(String::new())));
                    }
                }
            }
        });
    }

    /// Drains finished background lookups, persists newly resolved names to disk, and updates `players`.
    pub fn poll_and_apply(&mut self, players: &mut [PlayerData]) -> bool {
        let batch: Vec<(String, Option<String>)> = {
            let mut q = self.completed.lock();
            if q.is_empty() {
                return false;
            }
            std::mem::take(&mut *q)
        };

        let mut dirty_cache = false;
        for (uuid, res) in batch {
            self.in_flight.remove(&uuid);
            match res {
                // Sentinel `Some("")` means transient network error: don't cache permanently
                Some(ref s) if s.is_empty() => {}
                other => {
                    self.cache.insert(uuid, other);
                    dirty_cache = true;
                }
            }
        }
        if dirty_cache {
            self.save_cache();
        }
        self.apply_cached_to_players(players);
        true
    }

    pub fn apply_cached_to_players(&self, players: &mut [PlayerData]) {
        for p in players.iter_mut() {
            let Some(uuid) = p.uuid_string() else {
                continue;
            };
            let key = uuid.to_ascii_lowercase();
            if let Some(Some(name)) = self.cache.get(&key) {
                let is_sp_label =
                    p.is_singleplayer || p.display_name.ends_with("(Singleplayer)");
                p.display_name = if is_sp_label {
                    format!("{name} (Singleplayer)")
                } else {
                    name.clone()
                };
            }
        }
    }
}
