// 书库应用的 i18n 装配（见 docs/07 第 7 节）：读 `language` 设置 → 建实例 → 接管错误文案。
import { useCallback, useEffect, useMemo, useState } from "react";

import { setErrorMessageTranslator, type IpcClient } from "@comic-suite/ipc";
import {
  createI18n,
  resolveLanguage,
  type I18nInstance,
  type Language,
  type LanguageSetting,
} from "@comic-suite/ui";

import libraryEn from "../locales/en/library.json";
import libraryZh from "../locales/zh-CN/library.json";

export interface AppI18n {
  i18n: I18nInstance;
  /** 当前语言设置（`system` / `zh-CN` / `en`）。 */
  languageSetting: LanguageSetting;
  /** 切换并持久化语言设置。 */
  setLanguageSetting: (setting: LanguageSetting) => void;
}

export function useAppI18n(ipc: IpcClient): AppI18n {
  // 默认中文（docs/07 第 7 节：zh-CN 默认），读到设置后再切
  const [languageSetting, setLanguageSettingState] = useState<LanguageSetting>("zh-CN");
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const setting = await ipc.settingsGet("language");
        if (cancelled || typeof setting !== "string") return;
        if (setting === "system" || setting === "zh-CN" || setting === "en") {
          setLanguageSettingState(setting);
        }
      } catch {
        // 设置读不到时保持默认语言
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc]);

  const language: Language = resolveLanguage(languageSetting);
  const i18n = useMemo(
    () =>
      createI18n({
        language,
        resources: {
          "zh-CN": { library: libraryZh },
          en: { library: libraryEn },
        },
      }),
    [language],
  );

  // 后端错误按 messageKey 翻译（`describeError` 全局生效）
  useEffect(() => {
    setErrorMessageTranslator((key) => i18n.t(key) || undefined);
    return () => setErrorMessageTranslator(null);
  }, [i18n]);

  const setLanguageSetting = useCallback(
    (setting: LanguageSetting) => {
      setLanguageSettingState(setting);
      void ipc.settingsSet("language", setting).catch(() => undefined);
    },
    [ipc],
  );

  return { i18n, languageSetting, setLanguageSetting };
}
