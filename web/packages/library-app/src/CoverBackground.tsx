// 背景层（见 docs/05 LIB-37）：两层交叉淡入淡出 + 可读性遮罩。
//
// 数据来源：`useCoverBackground` 的 URL 栈与设置；消费方：`App`（渲染在网格区域之下）。
import { useEffect, useState } from "react";

import { FADE_MS, type BackgroundSettings } from "./backgroundCover";
import styles from "./library.module.css";

export interface CoverBackgroundProps {
  layers: readonly string[];
  settings: BackgroundSettings;
}

/** 单层：挂载后由 0 淡入到目标不透明度；被新层顶掉时淡出。 */
function Layer({
  url,
  opacity,
  blur,
  fadeIn,
}: {
  url: string;
  opacity: number;
  blur: number;
  fadeIn: boolean;
}) {
  const [visible, setVisible] = useState(!fadeIn);
  useEffect(() => {
    if (!fadeIn) return;
    const raf = requestAnimationFrame(() => setVisible(true));
    return () => cancelAnimationFrame(raf);
  }, [fadeIn]);
  return (
    <div
      className={styles.coverBackgroundLayer}
      data-testid="cover-background-layer"
      style={{
        backgroundImage: `url("${url}")`,
        opacity: visible ? opacity : 0,
        filter: `blur(${blur}px)`,
        transitionDuration: `${FADE_MS}ms`,
      }}
    />
  );
}

export function CoverBackground({ layers, settings }: CoverBackgroundProps) {
  if (!settings.enabled || layers.length === 0) {
    // 封面缺失 / 背景关闭：中性渐变兜底（不遮挡内容）
    return null;
  }
  return (
    <div className={styles.coverBackgroundWrap} aria-hidden="true" data-testid="cover-background">
      {layers.map((url, index) => (
        <Layer
          key={url}
          url={url}
          opacity={settings.opacity}
          blur={settings.blur}
          fadeIn={index === layers.length - 1}
        />
      ))}
      <div className={styles.coverBackgroundScrim} />
    </div>
  );
}
