import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { I18nProvider, createI18n } from "@comic-suite/ui";

import libraryZh from "../locales/zh-CN/library.json";
import { ServerPanel, serverUrl } from "./ServerPanel";

describe("ServerPanel（M7-7）", () => {
  it("绑定 0.0.0.0 时用局域网地址，绑定具体地址时用它", () => {
    expect(serverUrl("0.0.0.0", 8737, "192.168.1.8")).toBe("http://192.168.1.8:8737/");
    expect(serverUrl("", 9000, "192.168.1.8")).toBe("http://192.168.1.8:9000/");
    expect(serverUrl("127.0.0.1", 8737, "192.168.1.8")).toBe("http://127.0.0.1:8737/");
  });

  it("显示手机访问地址与二维码", async () => {
    const i18n = createI18n({
      language: "zh-CN",
      resources: { "zh-CN": { library: libraryZh }, en: {} },
    });
    render(
      <I18nProvider i18n={i18n}>
        <ServerPanel
          bind="0.0.0.0"
          port={8737}
          pairingRequired
          lanAddress="192.168.1.8"
          onSetBind={() => undefined}
          onSetPort={() => undefined}
          onSetPairingRequired={() => undefined}
        />
      </I18nProvider>,
    );
    expect(screen.getByTestId("server-url")).toHaveTextContent("http://192.168.1.8:8737/");
    expect(await screen.findByTestId("server-qr")).toBeInTheDocument();
    expect(screen.getByLabelText("要求配对码")).toBeChecked();
  });
});
