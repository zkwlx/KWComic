//! i18n key 常量（见 `docs/07-ui-ux-and-shortcuts.md` 第 7 节）。
//!
//! 规则：`<模块>.<区域>.<语义>`，全小写，点分。

pub mod keys {
    pub const ERR_NOT_FOUND: &str = "errors.common.not_found";
    pub const ERR_PERMISSION_DENIED: &str = "errors.common.permission_denied";
    pub const ERR_ARCHIVE_CORRUPT: &str = "errors.archive.corrupt";
    pub const ERR_ARCHIVE_ENCRYPTED: &str = "errors.archive.encrypted";
    pub const ERR_UNSUPPORTED_FORMAT: &str = "errors.archive.unsupported_format";
    pub const ERR_DATABASE_BUSY: &str = "errors.database.busy";
    pub const ERR_DATABASE_CORRUPT: &str = "errors.database.corrupt";
    pub const ERR_JOB_CONFLICT: &str = "errors.job.conflict";
    pub const ERR_JOB_CANCELLED: &str = "errors.job.cancelled";
    pub const ERR_OUT_OF_MEMORY: &str = "errors.system.out_of_memory";
    pub const ERR_NETWORK: &str = "errors.network.failed";
    pub const ERR_INVALID_INPUT: &str = "errors.common.invalid_input";
    pub const ERR_INTERNAL: &str = "errors.system.internal";

    /// 全部错误 key，供测试与前端校验使用。
    pub const ALL_ERROR_KEYS: [&str; 13] = [
        ERR_NOT_FOUND,
        ERR_PERMISSION_DENIED,
        ERR_ARCHIVE_CORRUPT,
        ERR_ARCHIVE_ENCRYPTED,
        ERR_UNSUPPORTED_FORMAT,
        ERR_DATABASE_BUSY,
        ERR_DATABASE_CORRUPT,
        ERR_JOB_CONFLICT,
        ERR_JOB_CANCELLED,
        ERR_OUT_OF_MEMORY,
        ERR_NETWORK,
        ERR_INVALID_INPUT,
        ERR_INTERNAL,
    ];
}

#[cfg(test)]
mod tests {
    use super::keys;

    #[test]
    fn keys_follow_naming_convention() {
        for key in keys::ALL_ERROR_KEYS {
            assert!(key.starts_with("errors."), "{key} 必须以 errors. 开头");
            assert!(
                key.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_'),
                "{key} 只能是 [a-z0-9._]"
            );
            assert!(!key.ends_with('.'), "{key} 不能以点结尾");
        }
    }

    #[test]
    fn error_keys_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for key in keys::ALL_ERROR_KEYS {
            assert!(seen.insert(key), "重复的 key: {key}");
        }
    }
}
