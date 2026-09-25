// 错误码 → 用户可读文案（临时集中表；i18n 层落地后迁入 locales，见 docs/07 第 7 节）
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

/** 把任意异常转成一句用户能看懂的说明。 */
export function describeError(error: unknown): string {
  if (error instanceof BackendError) {
    const detail = error.detail ? `（${error.detail}）` : "";
    return `${MESSAGES[error.code] ?? error.code}${detail}`;
  }
  if (error instanceof Error) {
    return error.message;
  }
  return String(error);
}
