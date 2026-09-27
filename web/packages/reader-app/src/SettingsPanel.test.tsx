import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { createMockClient, type SettingKey, type SettingValue } from "@comic-suite/ipc";
import { I18nProvider, createI18n } from "@comic-suite/ui";

import { SettingsPanel, type ReaderSettingsValues } from "./SettingsPanel";
import readerZh from "../locales/zh-CN/reader.json";

/// 新文案走 i18n：测真实语言包，而不是 key。
function renderPanel(ui: React.ReactElement) {
  const i18n = createI18n({
    language: "zh-CN",
    resources: { "zh-CN": { reader: readerZh }, en: {} },
  });
  return render(<I18nProvider i18n={i18n}>{ui}</I18nProvider>);
}

const VALUES: ReaderSettingsValues = {
  themeMode: "dark",
  backgroundColor: "#202020",
  prefetchPages: 2,
  memoryBudgetMb: 768,
  pageCacheMb: 1024,
  imageFiltersDefault: "",
  imageScaling: "lanczos3",
  imageVsync: true,
  lowPerformanceMode: false,
  continuousMode: "normal",
  thumbnailFlowSoftware: false,
  thumbnailFlowPreset: "stripe",
  externalArchiveFallback: false,
};

describe("SettingsPanel", () => {
  it("按分组展示设置项并写入后端", async () => {
    const saved: Array<[SettingKey, SettingValue]> = [];
    const base = createMockClient();
    const ipc = {
      ...base,
      settingsSet: async (key: SettingKey, value: SettingValue) => {
        saved.push([key, value]);
        await base.settingsSet(key, value);
      },
    };
    const onChange = vi.fn();
    render(
      <SettingsPanel
        ipc={ipc}
        values={VALUES}
        onChange={onChange}
        onOpenShortcuts={() => undefined}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );

    for (const group of ["显示", "图像", "性能", "阅读"]) {
      expect(screen.getByTestId(`settings-group-${group}`)).toBeInTheDocument();
    }

    fireEvent.change(screen.getByLabelText("缩放算法"), { target: { value: "nearest" } });
    await waitFor(() => expect(saved).toContainEqual(["imageScaling", "nearest"]));
    expect(onChange).toHaveBeenCalledWith("imageScaling", "nearest");

    fireEvent.click(screen.getByLabelText("低性能模式"));
    await waitFor(() => expect(saved).toContainEqual(["lowPerformanceMode", true]));
  });

  it("磁盘交付缓存：显示占用、可清空、可改上限（READ-31）", async () => {
    const sizes: number[] = [];
    let cleared = 0;
    const base = createMockClient();
    const ipc = {
      ...base,
      pageCacheStats: async () => ({
        bytes: 3 * 1024 * 1024,
        capacityBytes: 1024 * 1024 * 1024,
        entries: 12,
        directory: "/tmp/pages",
      }),
      clearPageCache: async () => {
        cleared += 1;
        return 3 * 1024 * 1024;
      },
      setPageCacheMb: async (mb: number) => {
        sizes.push(mb);
        return {
          bytes: 0,
          capacityBytes: mb * 1024 * 1024,
          entries: 0,
          directory: "/tmp/pages",
        };
      },
    };
    const onChange = vi.fn();
    renderPanel(
      <SettingsPanel
        ipc={ipc}
        values={VALUES}
        onChange={onChange}
        onOpenShortcuts={() => undefined}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );

    await waitFor(() =>
      expect(screen.getByTestId("page-cache-usage")).toHaveTextContent(
        "3.0 MB / 1024.0 MB · 12 项",
      ),
    );

    fireEvent.click(screen.getByTestId("page-cache-clear"));
    await waitFor(() => expect(cleared).toBe(1));

    fireEvent.change(screen.getByLabelText("磁盘缓存上限"), { target: { value: "512" } });
    await waitFor(() => expect(sizes).toEqual([512]));
    expect(onChange).toHaveBeenCalledWith("pageCacheMb", 512);
  });

  it("写入失败时提示且不静默", async () => {
    const base = createMockClient();
    const ipc = {
      ...base,
      settingsSet: async () => {
        throw new Error("设置写入失败");
      },
    };
    render(
      <SettingsPanel
        ipc={ipc}
        values={VALUES}
        onChange={() => undefined}
        onOpenShortcuts={() => undefined}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );

    fireEvent.change(screen.getByLabelText("缩放算法"), { target: { value: "bilinear" } });
    await waitFor(() =>
      expect(screen.getByTestId("settings-error")).toHaveTextContent("设置写入失败"),
    );
  });
});
