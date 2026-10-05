//! 智能列表：把搜索语法存成侧栏条目（`docs/17` 第一梯队 #4；对标 Calibre 的虚拟库 / 保存搜索、
//! ComicRack 的 Smart Lists）。
//!
//! 数据来源 / 唯一写入方：本模块（库内设置键 `smartLists`，JSON 数组）。
//! 消费方：书库应用的侧栏「智能列表」分区（点击 = 把查询填进搜索框）与保存 / 删除对话框。

use serde::{Deserialize, Serialize};

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 库内设置键（每库一份；查询里会用到本库的标签 / 列表，跨库没有意义）。
pub const SMART_LISTS_KEY: &str = "smartLists";
/// 上限：侧栏是给人扫的，不是第二个搜索引擎。
const MAX_SMART_LISTS: usize = 50;
/// 名称长度上限（与标签 / 阅读列表一致）。
const MAX_NAME_CHARS: usize = 64;

/// 一条智能列表：名字 + 搜索语法原文（`docs/05` LIB-10 的语法，含 `list:` / `label:` 字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartList {
    pub name: String,
    pub query: String,
}

impl LibraryStore {
    /// 全部智能列表。设置缺失 / 为空 → 空表；JSON 损坏 → 记 warn 按空表处理（不阻塞书库打开）。
    pub fn smart_lists(&self) -> Result<Vec<SmartList>, LibraryError> {
        let Some(raw) = self.setting(SMART_LISTS_KEY)? else {
            return Ok(Vec::new());
        };
        if raw.trim().is_empty() {
            return Ok(Vec::new());
        }
        match serde_json::from_str::<Vec<SmartList>>(&raw) {
            Ok(lists) => Ok(lists
                .into_iter()
                .filter(|list| !list.name.trim().is_empty() && !list.query.trim().is_empty())
                .collect()),
            Err(error) => {
                tracing::warn!(%error, "智能列表设置损坏，按空表处理");
                Ok(Vec::new())
            }
        }
    }

    /// 保存一条（同名覆盖；超出上限时丢最旧的一条），返回保存后的全部列表。
    pub fn save_smart_list(&self, list: &SmartList) -> Result<Vec<SmartList>, LibraryError> {
        let name = list.name.trim();
        if name.is_empty() {
            return Err(LibraryError::Invalid("智能列表名称不能为空".to_string()));
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(LibraryError::Invalid(format!(
                "智能列表名称不能超过 {MAX_NAME_CHARS} 个字符"
            )));
        }
        let query = list.query.trim();
        if query.is_empty() {
            return Err(LibraryError::Invalid("智能列表的查询不能为空".to_string()));
        }
        let mut lists = self.smart_lists()?;
        lists.retain(|existing| existing.name != name);
        lists.push(SmartList {
            name: name.to_string(),
            query: query.to_string(),
        });
        while lists.len() > MAX_SMART_LISTS {
            lists.remove(0);
        }
        self.write_smart_lists(&lists)?;
        tracing::info!(name, query, "已保存智能列表");
        Ok(lists)
    }

    /// 删除一条；返回是否真的删掉了。
    pub fn delete_smart_list(&self, name: &str) -> Result<bool, LibraryError> {
        let mut lists = self.smart_lists()?;
        let before = lists.len();
        lists.retain(|existing| existing.name != name);
        if lists.len() == before {
            return Ok(false);
        }
        self.write_smart_lists(&lists)?;
        tracing::info!(name, "已删除智能列表");
        Ok(true)
    }

    fn write_smart_lists(&self, lists: &[SmartList]) -> Result<(), LibraryError> {
        let json = serde_json::to_string(lists)
            .map_err(|error| LibraryError::Database(error.to_string()))?;
        self.set_setting(SMART_LISTS_KEY, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, LibraryStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        (dir, store)
    }

    fn list(name: &str, query: &str) -> SmartList {
        SmartList {
            name: name.to_string(),
            query: query.to_string(),
        }
    }

    #[test]
    fn saves_lists_and_overwrites_by_name() {
        let (_dir, store) = store();
        assert!(store.smart_lists().expect("空表").is_empty());

        store
            .save_smart_list(&list("高分未读", "rating>=4 AND read:false"))
            .expect("保存");
        store
            .save_smart_list(&list("最近添加", "added<7"))
            .expect("保存");
        let saved = store.smart_lists().expect("列表");
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].name, "高分未读");

        // 同名覆盖（不追加）
        store
            .save_smart_list(&list("高分未读", "rating>=4.5"))
            .expect("覆盖");
        let saved = store.smart_lists().expect("列表");
        assert_eq!(saved.len(), 2);
        let updated = saved
            .iter()
            .find(|list| list.name == "高分未读")
            .expect("覆盖后仍应存在");
        assert_eq!(updated.query, "rating>=4.5");
    }

    #[test]
    fn deletes_by_name() {
        let (_dir, store) = store();
        store
            .save_smart_list(&list("A", "read:false"))
            .expect("保存");
        assert!(store.delete_smart_list("A").expect("删除"));
        assert!(!store.delete_smart_list("A").expect("再删"));
        assert!(store.smart_lists().expect("列表").is_empty());
    }

    #[test]
    fn rejects_empty_name_or_query() {
        let (_dir, store) = store();
        assert!(store.save_smart_list(&list("  ", "read:false")).is_err());
        assert!(store.save_smart_list(&list("空查询", "  ")).is_err());
    }

    #[test]
    fn corrupt_setting_is_treated_as_empty() {
        let (_dir, store) = store();
        store
            .set_setting(SMART_LISTS_KEY, "{not json")
            .expect("写坏");
        assert!(store.smart_lists().expect("按空表处理").is_empty());
    }
}
