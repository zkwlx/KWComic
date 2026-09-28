// i18n 一致性守卫（见 docs/07 第 7 节）：
// 1) zh-CN / en 的 key 集合必须完全一致；2) Rust 的错误 key 必须在两套文案里都存在。
import { describe, expect, it } from "vitest";

import { ERROR_MESSAGE_KEYS, setErrorMessageTranslator, BackendError, describeError } from "@comic-suite/ipc";
import { createI18n } from "@comic-suite/ui";

import libraryEn from "../locales/en/library.json";
import libraryZh from "../locales/zh-CN/library.json";
import commonEn from "../../ui/locales/en/common.json";
import commonZh from "../../ui/locales/zh-CN/common.json";
import errorsEn from "../../ui/locales/en/errors.json";
import errorsZh from "../../ui/locales/zh-CN/errors.json";

/** 摊平成 `a.b.c` → 文案。 */
function flatten(tree: Record<string, unknown>, prefix = ""): Record<string, string> {
  const flat: Record<string, string> = {};
  for (const [key, value] of Object.entries(tree)) {
    const path = prefix === "" ? key : `${prefix}.${key}`;
    if (typeof value === "string") flat[path] = value;
    else if (value !== null && typeof value === "object") {
      Object.assign(flat, flatten(value as Record<string, unknown>, path));
    }
  }
  return flat;
}

function expectSameKeys(zh: Record<string, unknown>, en: Record<string, unknown>, name: string) {
  const zhKeys = Object.keys(flatten(zh)).sort();
  const enKeys = Object.keys(flatten(en)).sort();
  expect(enKeys, `${name} 的 en 与 zh-CN key 必须一致`).toEqual(zhKeys);
}

describe("i18n 文案", () => {
  it("每种语言的两个包 key 完全一致", () => {
    expectSameKeys(commonZh, commonEn, "common");
    expectSameKeys(errorsZh, errorsEn, "errors");
    expectSameKeys(libraryZh, libraryEn, "library");
  });

  it("Rust 的 13 个错误 key 在 zh-CN / en 里都有非空文案", () => {
    for (const language of ["zh-CN", "en"] as const) {
      const i18n = createI18n({
        language,
        resources: { "zh-CN": { library: libraryZh }, en: { library: libraryEn } },
      });
      for (const key of Object.values(ERROR_MESSAGE_KEYS)) {
        const text = i18n.t(key);
        expect(text, `${language} 缺少 ${key}`).not.toBe(key);
        expect(text.trim().length).toBeGreaterThan(0);
      }
    }
  });

  it("describeError 走 i18n（英文实例给出英文文案，未接入时回落中文兜底）", () => {
    const i18n = createI18n({ language: "en" });
    setErrorMessageTranslator((key) => i18n.t(key) || undefined);
    const error = new BackendError({
      code: "archiveEncrypted",
      messageKey: "errors.archive.encrypted",
      retryable: false,
      detail: "password required",
    });
    expect(describeError(error)).toBe(
      "The archive is encrypted (password input is not supported yet)（password required）",
    );
    setErrorMessageTranslator(null);
    expect(describeError(error)).toContain("压缩包已加密");
  });
});
