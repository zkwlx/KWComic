// 错误码 → 用户可读文案。
//
// 正式文案在 `@comic-suite/ui` 的 locales（zh-CN/en 的 errors 命名空间，key 由 Rust
// `comic_core::i18n::keys` 提供）；这里保留一份中文兜底，供未初始化 i18n 的场景
// （单测、纯 IPC 消费者）使用，并通过 `setErrorMessageTranslator` 接入 i18n。
import { BackendError } from "./client";
import type { ErrorCode } from "./types";

const MESSAGES: Record<ErrorCode, string> = {
  notFound: "找不到文件或打开会话已失效",
  permissionDenied: "没有权限读取这个文件（检查文件权限或所在磁盘）",
  archiveCorrupt: "压缩包损坏或无法解析",
  archiveEncrypted: "压缩包已加密（暂不支持输入密码）",
  unsupportedFormat: "暂不支持这种格式；当前支持 CBZ / ZIP / CBR / CB7 / 图片目录",
  databaseBusy: "数据库忙，请稍后重试",
  databaseCorrupt: "阅读记录数据库损坏",
  jobConflict: "已有任务在运行，请稍后重试",
  jobCancelled: "任务已取消",
  outOfMemory: "内存不足，请先关闭其它应用",
  networkError: "网络请求失败",
  invalidInput: "输入不合法",
  internal: "内部错误",
};

/** 由 i18n 层注入的翻译函数（`t(messageKey)`）。 */
type MessageTranslator = (messageKey: string) => string | undefined;
let translator: MessageTranslator | null = null;

/** i18n 初始化后调用；传 null 恢复内置中文兜底。 */
export function setErrorMessageTranslator(next: MessageTranslator | null): void {
  translator = next;
}

/**
 * 错误码 → i18n key，与 Rust `comic_core::i18n::keys` 一一对应（那里是权威定义）。
 * 后端返回的 `messageKey` 同值；这里再留一份是为了在 detail 缺失时也能翻译。
 */
export const ERROR_MESSAGE_KEYS: Record<ErrorCode, string> = {
  notFound: "errors.common.not_found",
  permissionDenied: "errors.common.permission_denied",
  archiveCorrupt: "errors.archive.corrupt",
  archiveEncrypted: "errors.archive.encrypted",
  unsupportedFormat: "errors.archive.unsupported_format",
  databaseBusy: "errors.database.busy",
  databaseCorrupt: "errors.database.corrupt",
  jobConflict: "errors.job.conflict",
  jobCancelled: "errors.job.cancelled",
  outOfMemory: "errors.system.out_of_memory",
  networkError: "errors.network.failed",
  invalidInput: "errors.common.invalid_input",
  internal: "errors.system.internal",
};

/** 后端给的 `messageKey`（未知错误码返回 null）。 */
export function errorMessageKey(error: unknown): string | null {
  if (!(error instanceof BackendError)) return null;
  return error.messageKey !== "" ? error.messageKey : (ERROR_MESSAGE_KEYS[error.code] ?? null);
}

/** 把任意异常转成一句用户能看懂的说明。 */
export function describeError(error: unknown): string {
  if (error instanceof BackendError) {
    const detail = error.detail ? `（${error.detail}）` : "";
    const key = errorMessageKey(error) ?? "";
    const translated = key === "" ? undefined : translator?.(key);
    return `${translated ?? MESSAGES[error.code] ?? error.code}${detail}`;
  }
  if (error instanceof Error) {
    return error.message;
  }
  return String(error);
}
