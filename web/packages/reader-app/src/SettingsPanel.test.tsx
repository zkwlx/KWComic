import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { createMockClient, type SettingKey, type SettingValue } from "@comic-suite/ipc";

import { SettingsPanel, type ReaderSettingsValues } from "./SettingsPanel";

const VALUES: ReaderSettingsValues = {
  themeMode: "dark",
  backgroundColor: "#202020",
  prefetchPages: 2,
  memoryBudgetMb: 768,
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
