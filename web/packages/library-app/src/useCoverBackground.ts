// 背景图 hook（见 docs/05 LIB-37）：读设置 → 维护两层淡入淡出 → 低帧率自动关闭。
//
// 数据来源：`settingsGet`（libraryBackground*）+ 当前选中漫画；消费方：`App` 的背景层与 Inspector 的「外观」。
import { useCallback, useEffect, useRef, useState } from "react";

import type { ComicRowDto, IpcClient } from "@comic-suite/ipc";

import {
  clampBlur,
  clampOpacity,
  coverBackgroundUrl,
  DEFAULT_BACKGROUND_SETTINGS,
  FADE_MS,
  FPS_WINDOW_MS,
  pushBackgroundUrl,
  shouldDisableForPerformance,
  type BackgroundSettings,
  type FpsSample,
} from "./backgroundCover";

export interface CoverBackground {
  settings: BackgroundSettings;
  /** 渲染用的 URL 栈（最多两层：旧层正在淡出）。 */
  layers: string[];
  /** 因帧率不足在本会话内自动关闭（设置不改动，下次启动仍按用户设置）。 */
  autoDisabled: boolean;
  setEnabled: (enabled: boolean) => void;
  setOpacity: (opacity: number) => void;
  setBlur: (blur: number) => void;
}

export function useCoverBackground(
  ipc: IpcClient,
  comic: ComicRowDto | null,
  onAutoDisable?: () => void,
): CoverBackground {
  const [settings, setSettings] = useState<BackgroundSettings>(DEFAULT_BACKGROUND_SETTINGS);
  const [layers, setLayers] = useState<string[]>([]);
  const [autoDisabled, setAutoDisabled] = useState(false);
  /** 回调放进 ref：帧率采样不能被父组件每次渲染打断（否则窗口永远攒不满）。 */
  const onAutoDisableRef = useRef(onAutoDisable);
  useEffect(() => {
    onAutoDisableRef.current = onAutoDisable;
  }, [onAutoDisable]);

  // 设置来自应用设置文件（settings.json），与库无关
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [enabled, opacity, blur] = await Promise.all([
          ipc.settingsGet("libraryBackgroundFromCover"),
          ipc.settingsGet("libraryBackgroundOpacity"),
          ipc.settingsGet("libraryBackgroundBlur"),
        ]);
        if (cancelled) return;
        setSettings({
          enabled: enabled === true,
          opacity: clampOpacity(typeof opacity === "number" ? opacity : DEFAULT_BACKGROUND_SETTINGS.opacity),
          blur: clampBlur(typeof blur === "number" ? blur : DEFAULT_BACKGROUND_SETTINGS.blur),
        });
      } catch {
        // 设置读不到时保持默认（关闭），不影响书库使用
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ipc]);

  const active = settings.enabled && !autoDisabled;

  // 选中漫画变化 → 推入背景栈；旧层在淡出结束后移除
  useEffect(() => {
    if (!active) {
      setLayers([]);
      return;
    }
    const url = coverBackgroundUrl(comic);
    setLayers((current) => pushBackgroundUrl(current, url));
  }, [active, comic]);

  useEffect(() => {
    if (layers.length < 2) return;
    const timer = setTimeout(() => {
      setLayers((current) => (current.length > 1 ? current.slice(-1) : current));
    }, FADE_MS + 50);
    return () => clearTimeout(timer);
  }, [layers]);

  // 帧率保护：只有背景开启时才采样
  const samplesRef = useRef<FpsSample[]>([]);
  useEffect(() => {
    if (!active) {
      samplesRef.current = [];
      return;
    }
    let raf = 0;
    let frames = 0;
    let windowStart = performance.now();
    const tick = () => {
      frames += 1;
      const now = performance.now();
      if (now - windowStart >= 1_000) {
        const sample: FpsSample = { atMs: now, fps: (frames * 1_000) / (now - windowStart) };
        frames = 0;
        windowStart = now;
        const samples = [...samplesRef.current, sample].filter(
          (item) => now - item.atMs <= FPS_WINDOW_MS * 2,
        );
        samplesRef.current = samples;
        if (shouldDisableForPerformance(samples, now)) {
          setAutoDisabled(true);
          onAutoDisableRef.current?.();
          return;
        }
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [active]);

  const persist = useCallback(
    async (key: "libraryBackgroundFromCover" | "libraryBackgroundOpacity" | "libraryBackgroundBlur", value: boolean | number) => {
      try {
        await ipc.settingsSet(key, value);
      } catch {
        // 设置写失败不阻塞交互（下次改动会再写一次）
      }
    },
    [ipc],
  );

  const setEnabled = useCallback(
    (enabled: boolean) => {
      setSettings((current) => ({ ...current, enabled }));
      setAutoDisabled(false);
      void persist("libraryBackgroundFromCover", enabled);
    },
    [persist],
  );

  const setOpacity = useCallback(
    (opacity: number) => {
      const value = clampOpacity(opacity);
      setSettings((current) => ({ ...current, opacity: value }));
      void persist("libraryBackgroundOpacity", value);
    },
    [persist],
  );

  const setBlur = useCallback(
    (blur: number) => {
      const value = clampBlur(blur);
      setSettings((current) => ({ ...current, blur: value }));
      void persist("libraryBackgroundBlur", value);
    },
    [persist],
  );

  return { settings, layers, autoDisabled, setEnabled, setOpacity, setBlur };
}
