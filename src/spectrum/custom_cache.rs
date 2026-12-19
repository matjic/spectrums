use super::{Chamber, KINDS};
use anyhow::Result;
use std::{
    future::Future,
    sync::{Arc, Mutex},
};
use tokio::sync::{Notify, OnceCell};

const CAPACITY: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    chamber: Chamber,
    congress: i32,
    mask: u8,
    pub(super) topic: super::topics::Filter,
}

impl Key {
    pub(super) fn new(chamber: Chamber, congress: i32, types: Option<&str>) -> Option<Self> {
        let mut mask = 0;
        let mut count = 0;
        for kind in types.unwrap_or("passage").split(',') {
            let index = KINDS.iter().position(|known| *known == kind)?;
            mask |= 1 << index;
            count += 1;
            if count > KINDS.len() {
                return None;
            }
        }
        Some(Self {
            chamber,
            congress,
            mask,
            topic: Default::default(),
        })
    }

    pub(super) fn at(&self, congress: i32) -> Self {
        Self {
            congress,
            ..self.clone()
        }
    }

    pub(super) fn types(&self) -> Vec<&'static str> {
        KINDS
            .into_iter()
            .enumerate()
            .filter_map(|(index, kind)| (self.mask & (1 << index) != 0).then_some(kind))
            .collect()
    }
}

type Entry<T> = Arc<OnceCell<Arc<T>>>;

pub(super) struct CustomCache<T, const LIMIT: usize = CAPACITY> {
    entries: Mutex<Vec<(Key, Entry<T>)>>,
    released: Notify,
}

impl<T, const LIMIT: usize> Default for CustomCache<T, LIMIT> {
    fn default() -> Self {
        Self {
            entries: Mutex::default(),
            released: Notify::new(),
        }
    }
}

struct Lease<'a, T> {
    cell: Option<Entry<T>>,
    released: &'a Notify,
}

impl<T> Drop for Lease<'_, T> {
    fn drop(&mut self) {
        drop(self.cell.take());
        self.released.notify_waiters();
    }
}

impl<T, const LIMIT: usize> CustomCache<T, LIMIT> {
    fn entry(&self, key: &Key) -> Option<Entry<T>> {
        let mut entries = self.entries.lock().unwrap();
        let entry = if let Some(index) = entries.iter().position(|(existing, _)| existing == key) {
            entries.remove(index).1
        } else {
            if entries.len() == LIMIT {
                let idle = entries
                    .iter()
                    .position(|(_, cell)| Arc::strong_count(cell) == 1)?;
                entries.remove(idle);
            }
            Arc::new(OnceCell::new())
        };
        entries.push((key.clone(), Arc::clone(&entry)));
        Some(entry)
    }

    pub(super) async fn get(
        &self,
        key: Key,
        load: impl Future<Output = Result<T>>,
    ) -> Result<Arc<T>> {
        let entry = loop {
            // Subscribe before checking capacity so a concurrent release cannot be missed.
            let released = self.released.notified();
            tokio::pin!(released);
            released.as_mut().enable();
            if let Some(entry) = self.entry(&key) {
                break entry;
            }
            released.await;
        };
        let lease = Lease {
            cell: Some(entry),
            released: &self.released,
        };
        let value = lease
            .cell
            .as_ref()
            .unwrap()
            .get_or_try_init(|| async { load.await.map(Arc::new) })
            .await?;
        Ok(Arc::clone(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn key(congress: i32) -> Key {
        Key::new(Chamber::House, congress, Some("resolution,amendment")).unwrap()
    }

    #[test]
    fn ignores_type_order_and_duplicates() {
        let result = Key::new(Chamber::House, 118, Some("amendment,resolution,amendment"));
        assert_eq!(result, Some(key(118)));
        assert_eq!(key(118).at(117), key(117));
        assert_ne!(
            result,
            Key::new(Chamber::Senate, 118, Some("resolution,amendment"))
        );
        assert!(Key::new(Chamber::House, 118, Some("invalid")).is_none());
    }

    #[tokio::test]
    async fn shares_concurrent_work_and_retries_errors() {
        let cache = CustomCache::<Value>::default();
        assert!(
            cache
                .get(key(118), async { anyhow::bail!("test failure") })
                .await
                .is_err()
        );
        let calls = AtomicUsize::new(0);
        let load = || async {
            calls.fetch_add(1, Ordering::Relaxed);
            tokio::task::yield_now().await;
            Ok(json!({"members": []}))
        };
        let (first, second) =
            tokio::join!(cache.get(key(118), load()), cache.get(key(118), load()));
        assert!(Arc::ptr_eq(&first.unwrap(), &second.unwrap()));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn evicts_least_recently_used_entry_at_capacity() {
        let cache = CustomCache::<Value>::default();
        for congress in 0..CAPACITY as i32 {
            cache
                .get(key(congress), async { Ok(json!(congress)) })
                .await
                .unwrap();
        }
        cache.get(key(0), async { unreachable!() }).await.unwrap();
        cache
            .get(key(CAPACITY as i32), async { Ok(json!(null)) })
            .await
            .unwrap();
        assert_eq!(cache.entries.lock().unwrap().len(), CAPACITY);
        assert_eq!(
            *cache
                .get(key(1), async { Ok(json!("reloaded")) })
                .await
                .unwrap(),
            json!("reloaded")
        );
    }
}
