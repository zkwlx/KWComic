// i18n 基础设施（见 docs/07 第 7 节）：i18next + react-i18next，命名空间 common/errors/library/reader。
//
// 数据来源：`language` 设置（`system` / `zh-CN` / `en`）与各应用的 locales 目录；
// 消费方：两个应用的根组件（`I18nProvider`）与所有 `useI18n()` 调用点。
import i18next, { type i18n as I18nInstance } from "i18next";
import { I18nextProvider, initReactI18next, useTranslation } from "react-i18next";
import type { ReactNode } from "react";

import commonEn from "../../locales/en/common.json";
import commonZh from "../../locales/zh-CN/common.json";
import errorsEn from "../../locales/en/errors.json";
import errorsZh from "../../locales/zh-CN/errors.json";
import webEn from "../../locales/en/web.json";
import webZh from "../../locales/zh-CN/web.json";

/** 支持的语言（与 `docs/07` 第 7 节一致：zh-CN 默认 + en）。 */
export const LANGUAGES = ["zh-CN", "en"] as const;
export type Language = (typeof LANGUAGES)[number];
/** 语言设置的取值：`system` 按系统语言挑一个。 */
export type LanguageSetting = "system" | Language;

/** 翻译树（嵌套对象，叶子是文案）；`library` / `reader` 命名空间由应用自己注册。 */
export type TranslationTree = { [key: string]: string | TranslationTree };
export type NamespaceResources = Record<string, TranslationTree>;

/** `system` → 具体语言（非中文一律回落到英文）。 */
export function resolveLanguage(setting: LanguageSetting, systemLanguage?: string): Language {
  if (setting !== "system") return setting;
  const detected = systemLanguage ?? (typeof navigator === "undefined" ? "en" : navigator.language);
  return detected.toLowerCase().startsWith("zh") ? "zh-CN" : "en";
}

export interface CreateI18nOptions {
  language: Language;
  /** 应用自己的命名空间（如 `{ library: { "toolbar.update": "更新库" } }`）。 */
  resources?: Record<Language, NamespaceResources>;
}

/**
 * 建立 i18n 实例（每次调用一个新实例）。
 *
 * 关键点：`initImmediate: false` 让初始化**同步**完成，否则首帧渲染时 `t()` 还没有资源，
 * 会把 key 原样渲染出来（单测里表现为「找不到中文文案」）。
 */
export function createI18n({ language, resources }: CreateI18nOptions): I18nInstance {
  const merged = {
    "zh-CN": {
      common: commonZh,
      errors: errorsZh,
      web: webZh,
      ...(resources?.["zh-CN"] ?? {}),
    },
    en: { common: commonEn, errors: errorsEn, web: webEn, ...(resources?.en ?? {}) },
  };
  const instance = i18next.createInstance();
  void instance.use(initReactI18next).init({
    resources: merged,
    lng: language,
    fallbackLng: "zh-CN",
    defaultNS: "common",
    ns: Object.keys(merged["zh-CN"]),
    // docs/07 第 7 节的 key 形如 `<模块>.<区域>.<语义>`：把第一个点当命名空间分隔符，
    // 这样 `t("library.empty.no_library_title")` 会在 library 命名空间里查 `empty.*`。
    nsSeparator: ".",
    interpolation: { escapeValue: false },
    returnNull: false,
    // 资源内联，同步初始化：首帧就能拿到文案（异步初始化会先渲染出 key）
    initAsync: false,
  });
  return instance;
}

/** 切换语言（语言设置变化时调用）。 */
export function changeLanguage(instance: I18nInstance, language: Language): void {
  if (instance.language !== language) {
    void instance.changeLanguage(language);
  }
}

export interface I18nProviderProps {
  i18n: I18nInstance;
  children: ReactNode;
}

export function I18nProvider({ i18n, children }: I18nProviderProps) {
  return <I18nextProvider i18n={i18n}>{children}</I18nextProvider>;
}

/** 翻译 hook（`t("library.toolbar.update")`）。 */
export function useI18n() {
  return useTranslation();
}

export { i18next };
export type { I18nInstance };
