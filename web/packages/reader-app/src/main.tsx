import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { I18nProvider, createI18n, resolveLanguage } from "@comic-suite/ui";

import { App } from "./App";
import readerEn from "../locales/en/reader.json";
import readerZh from "../locales/zh-CN/reader.json";
import "./styles.css";

const container = document.getElementById("root");
if (!container) {
  throw new Error("找不到 #root 容器");
}

// 阅读器的 i18n（M6-4 的迁移仍在进行：目前只有设置面板的新文案走这里）
const i18n = createI18n({
  language: resolveLanguage("system"),
  resources: { "zh-CN": { reader: readerZh }, en: { reader: readerEn } },
});

createRoot(container).render(
  <StrictMode>
    <I18nProvider i18n={i18n}>
      <App />
    </I18nProvider>
  </StrictMode>,
);
