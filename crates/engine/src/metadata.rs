//! Lazy, generation-scoped TTL metadata cache and search service.

use ds_domain::{AppResult, DatabaseSession, NamespaceMeta, SchemaObject, TableMeta};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use uuid::Uuid;

struct CacheEntry<T> {
    value: T,
    fetched_at: Instant,
}

#[derive(Default)]
struct ProfileMetadataCache {
    generation: u64,
    namespaces: Option<CacheEntry<Vec<NamespaceMeta>>>,
    objects: HashMap<String, CacheEntry<Vec<SchemaObject>>>,
    tables: HashMap<(String, String), CacheEntry<TableMeta>>,
}

pub struct MetadataEngine {
    ttl: Duration,
    cache: RwLock<HashMap<Uuid, ProfileMetadataCache>>,
}

impl MetadataEngine {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            cache: RwLock::new(HashMap::new()),
        }
    }

    pub async fn list_namespaces(
        &self,
        profile_id: Uuid,
        generation: u64,
        session: &Arc<dyn DatabaseSession>,
        force_refresh: bool,
    ) -> AppResult<Vec<NamespaceMeta>> {
        if !force_refresh {
            let guard = self.cache.read().await;
            if let Some(pc) = guard.get(&profile_id)
                && pc.generation == generation
                && let Some(ref entry) = pc.namespaces
                && entry.fetched_at.elapsed() < self.ttl
            {
                return Ok(entry.value.clone());
            }
        }

        let namespaces = session.list_namespaces().await?;
        let mut guard = self.cache.write().await;
        let pc = guard.entry(profile_id).or_default();
        if pc.generation != generation {
            *pc = ProfileMetadataCache {
                generation,
                ..Default::default()
            };
        }
        pc.namespaces = Some(CacheEntry {
            value: namespaces.clone(),
            fetched_at: Instant::now(),
        });
        Ok(namespaces)
    }

    pub async fn list_objects(
        &self,
        profile_id: Uuid,
        generation: u64,
        namespace: &str,
        session: &Arc<dyn DatabaseSession>,
        force_refresh: bool,
    ) -> AppResult<Vec<SchemaObject>> {
        if !force_refresh {
            let guard = self.cache.read().await;
            if let Some(pc) = guard.get(&profile_id)
                && pc.generation == generation
                && let Some(entry) = pc.objects.get(namespace)
                && entry.fetched_at.elapsed() < self.ttl
            {
                return Ok(entry.value.clone());
            }
        }

        let objects = session.list_objects(namespace).await?;
        let mut guard = self.cache.write().await;
        let pc = guard.entry(profile_id).or_default();
        if pc.generation != generation {
            *pc = ProfileMetadataCache {
                generation,
                ..Default::default()
            };
        }
        pc.objects.insert(
            namespace.to_string(),
            CacheEntry {
                value: objects.clone(),
                fetched_at: Instant::now(),
            },
        );
        Ok(objects)
    }

    pub async fn describe_table(
        &self,
        profile_id: Uuid,
        generation: u64,
        namespace: &str,
        table: &str,
        session: &Arc<dyn DatabaseSession>,
        force_refresh: bool,
    ) -> AppResult<TableMeta> {
        let key = (namespace.to_string(), table.to_string());
        if !force_refresh {
            let guard = self.cache.read().await;
            if let Some(pc) = guard.get(&profile_id)
                && pc.generation == generation
                && let Some(entry) = pc.tables.get(&key)
                && entry.fetched_at.elapsed() < self.ttl
            {
                return Ok(entry.value.clone());
            }
        }

        let meta = session.describe_table(namespace, table).await?;
        let mut guard = self.cache.write().await;
        let pc = guard.entry(profile_id).or_default();
        if pc.generation != generation {
            *pc = ProfileMetadataCache {
                generation,
                ..Default::default()
            };
        }
        pc.tables.insert(
            key,
            CacheEntry {
                value: meta.clone(),
                fetched_at: Instant::now(),
            },
        );
        Ok(meta)
    }

    /// Searches already-loaded metadata immediately without causing an introspection storm.
    pub async fn search_loaded(&self, profile_id: Uuid, query: &str) -> Vec<SchemaObject> {
        let needle = query.trim().to_ascii_lowercase();
        let guard = self.cache.read().await;
        let Some(pc) = guard.get(&profile_id) else {
            return Vec::new();
        };
        let mut matches = Vec::new();
        for entry in pc.objects.values() {
            for obj in &entry.value {
                if needle.is_empty()
                    || obj.name.to_ascii_lowercase().contains(&needle)
                    || obj.namespace.to_ascii_lowercase().contains(&needle)
                {
                    matches.push(obj.clone());
                }
            }
        }
        matches
    }

    pub async fn invalidate_profile(&self, profile_id: Uuid) {
        self.cache.write().await.remove(&profile_id);
    }
}
