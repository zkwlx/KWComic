//! 按字节预算淘汰的 LRU 缓存（见 `docs/04` 第 7 节）。

use std::collections::HashMap;

#[derive(Debug, Clone)]
struct Entry {
    bytes: Vec<u8>,
    last_used: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheStats {
    pub entries: usize,
    pub used_bytes: usize,
    pub capacity_bytes: usize,
}

/// 以键值对存储、按总字节数淘汰的缓存。
#[derive(Debug)]
pub struct ByteLru {
    capacity_bytes: usize,
    used_bytes: usize,
    clock: u64,
    entries: HashMap<String, Entry>,
}

impl ByteLru {
    pub fn new(capacity_bytes: usize) -> Self {
        Self {
            capacity_bytes,
            used_bytes: 0,
            clock: 0,
            entries: HashMap::new(),
        }
    }

    /// 读取并刷新使用时间。
    pub fn get(&mut self, key: &str) -> Option<&[u8]> {
        self.clock += 1;
        let clock = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.last_used = clock;
        Some(&entry.bytes)
    }

    /// 写入；超过预算时按最久未使用优先淘汰。
    pub fn put(&mut self, key: impl Into<String>, bytes: Vec<u8>) {
        let key = key.into();
        if bytes.len() > self.capacity_bytes {
            // 单条超过总预算：不缓存，并移除同键旧值
            self.remove(&key);
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.used_bytes = self.used_bytes.saturating_sub(old.bytes.len());
        }
        self.clock += 1;
        self.used_bytes += bytes.len();
        self.entries.insert(
            key,
            Entry {
                bytes,
                last_used: self.clock,
            },
        );
        self.evict_until_fit();
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn remove(&mut self, key: &str) -> bool {
        match self.entries.remove(key) {
            Some(entry) => {
                self.used_bytes = self.used_bytes.saturating_sub(entry.bytes.len());
                true
            }
            None => false,
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            entries: self.entries.len(),
            used_bytes: self.used_bytes,
            capacity_bytes: self.capacity_bytes,
        }
    }

    fn evict_until_fit(&mut self) {
        while self.used_bytes > self.capacity_bytes {
            let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.remove(&victim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_retrieves() {
        let mut cache = ByteLru::new(1024);
        cache.put("a", vec![1, 2, 3]);
        assert!(cache.contains("a"));
        assert_eq!(cache.get("a"), Some(&[1u8, 2, 3][..]));
        assert_eq!(cache.get("missing"), None);
    }

    #[test]
    fn evicts_least_recently_used_when_over_budget() {
        let mut cache = ByteLru::new(10);
        cache.put("a", vec![0; 6]);
        cache.put("b", vec![0; 4]);
        assert_eq!(cache.stats().used_bytes, 10);

        cache.get("a");
        cache.put("c", vec![0; 4]);

        assert!(cache.contains("a"), "最近使用的应保留");
        assert!(!cache.contains("b"), "最久未使用的应被淘汰");
        assert!(cache.contains("c"));
        assert!(cache.stats().used_bytes <= 10);
    }

    #[test]
    fn oversized_entry_is_not_cached() {
        let mut cache = ByteLru::new(4);
        cache.put("big", vec![0; 5]);
        assert!(!cache.contains("big"));
        assert_eq!(cache.stats().used_bytes, 0);
    }

    #[test]
    fn replacing_a_key_updates_byte_accounting() {
        let mut cache = ByteLru::new(100);
        cache.put("a", vec![0; 10]);
        cache.put("a", vec![0; 30]);
        assert_eq!(cache.stats().used_bytes, 30);
        assert_eq!(cache.stats().entries, 1);
    }

    #[test]
    fn remove_and_clear_update_accounting() {
        let mut cache = ByteLru::new(100);
        cache.put("a", vec![0; 10]);
        cache.put("b", vec![0; 20]);
        assert!(cache.remove("a"));
        assert!(!cache.remove("a"));
        assert_eq!(cache.stats().used_bytes, 20);
        cache.clear();
        assert_eq!(cache.stats().entries, 0);
        assert_eq!(cache.stats().used_bytes, 0);
    }

    #[test]
    fn evicts_multiple_entries_until_fit() {
        let mut cache = ByteLru::new(20);
        cache.put("a", vec![0; 5]);
        cache.put("b", vec![0; 5]);
        cache.put("c", vec![0; 5]);
        cache.put("d", vec![0; 15]);
        assert!(cache.stats().used_bytes <= 20);
        assert!(cache.contains("d"));
    }
}
