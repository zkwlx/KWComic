//! 定时扫描的判定（`docs/05` LIB-03 的触发表：启动时更新 / 定时 / 每日定时）。
//!
//! 纯逻辑，便于单测：给定设置、上次扫描时间与「现在」，判断这一分钟该不该扫。
//! 真正的扫描走 `scan::auto_scan_async`（静默增量，已有扫描在跑时会自己跳过）。

/// 判断现在是否该做一次定时扫描。
///
/// - `schedule = "off"`：从不；
/// - `"interval"`：距上次扫描 ≥ `interval_minutes`（`None` = 从没扫过 → 立即到期）；
/// - `"daily"`：本地时刻到了 `daily_time`（`HH:MM`）且**今天还没扫过**
///   （按 `utc_offset_seconds` 折算本地日；同一天只触发一次）。
pub(super) fn due_for_scheduled_scan(
    schedule: &str,
    interval_minutes: u32,
    daily_time: &str,
    last_scan_at: Option<i64>,
    now: i64,
    utc_offset_seconds: i32,
) -> bool {
    const DAY: i64 = 86_400;
    let local_now = now + i64::from(utc_offset_seconds);
    match schedule {
        "interval" => {
            let interval = i64::from(interval_minutes.max(1)) * 60;
            last_scan_at.is_none_or(|last| now - last >= interval)
        }
        "daily" => {
            let Some((hour, minute)) = parse_daily_time(daily_time) else {
                return false;
            };
            let target = i64::from(hour) * 3600 + i64::from(minute) * 60;
            let local_seconds = local_now.rem_euclid(DAY);
            if local_seconds < target || local_seconds >= target + 60 {
                return false; // 只在到点的那一分钟内触发
            }
            match last_scan_at {
                None => true,
                Some(last) => {
                    (last + i64::from(utc_offset_seconds)).div_euclid(DAY)
                        != local_now.div_euclid(DAY)
                }
            }
        }
        _ => false,
    }
}

/// `HH:MM` → `(时, 分)`；非法返回 `None`（设置层已校验，这里兜底）。
fn parse_daily_time(text: &str) -> Option<(u32, u32)> {
    let (hour, minute) = text.split_once(':')?;
    let hour = hour.parse::<u32>().ok()?;
    let minute = minute.parse::<u32>().ok()?;
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// 2026-10-06 03:00（东八区）对应的 epoch 秒。
    const AT_3AM: i64 = 1_791_226_800;
    const OFFSET: i32 = 8 * 3600;

    #[test]
    fn off_never_scans() {
        assert!(!due_for_scheduled_scan(
            "off", 60, "03:00", None, AT_3AM, OFFSET
        ));
    }

    #[test]
    fn interval_scans_when_due() {
        // 从没扫过 → 到期
        assert!(due_for_scheduled_scan(
            "interval", 60, "03:00", None, AT_3AM, OFFSET
        ));
        // 30 分钟前扫过 → 不到点
        assert!(!due_for_scheduled_scan(
            "interval",
            60,
            "03:00",
            Some(AT_3AM - 1800),
            AT_3AM,
            OFFSET
        ));
        // 61 分钟前扫过 → 到期
        assert!(due_for_scheduled_scan(
            "interval",
            60,
            "03:00",
            Some(AT_3AM - 3660),
            AT_3AM,
            OFFSET
        ));
    }

    #[test]
    fn daily_fires_once_at_the_local_time() {
        // 正好 03:00（本地）→ 触发
        assert!(due_for_scheduled_scan(
            "daily", 60, "03:00", None, AT_3AM, OFFSET
        ));
        // 同一分钟再来一次也不重复（今天已扫）
        assert!(!due_for_scheduled_scan(
            "daily",
            60,
            "03:00",
            Some(AT_3AM),
            AT_3AM + 30,
            OFFSET
        ));
        // 昨天扫过、今天到点 → 触发
        assert!(due_for_scheduled_scan(
            "daily",
            60,
            "03:00",
            Some(AT_3AM - 86_400),
            AT_3AM,
            OFFSET
        ));
        // 不在那一分钟（03:05）→ 不触发
        assert!(!due_for_scheduled_scan(
            "daily",
            60,
            "03:00",
            None,
            AT_3AM + 300,
            OFFSET
        ));
    }
}
