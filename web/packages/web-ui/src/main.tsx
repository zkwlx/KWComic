import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { I18nProvider, createI18n, resolveLanguage } from "@comic-suite/ui";

import { App } from "./App";
import "./styles.css";

const container = document.getElementById("root");
// 启动期错误只进控制台（i18n 还没建起来），按 AGENTS 的「日志可硬编码」豁免用英文
if (!container) throw new Error("#root container not found");

/** WebUI 语言跟随浏览器（M7-5；桌面端的语言设置不影响手机）。 */
const i18n = createI18n({ language: resolveLanguage("system") });

createRoot(container).render(
  <StrictMode>
    <I18nProvider i18n={i18n}>
      <App />
    </I18nProvider>
  </StrictMode>,
);
