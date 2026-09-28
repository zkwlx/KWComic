// 放大镜（见 docs/06 READ-20）：不改变整体缩放，在光标处显示细节。
// 数据来源：`comic://tile/<key>/<page>?x&y&w&h&scale`（后端按原始像素裁剪并缩放）。
import type { ReaderStateDto } from "@comic-suite/ipc";

import { magnifierTileUrl, type MagnifierSpec } from "./reader-view";
import styles from "./reader.module.css";

export interface MagnifierProps {
  state: ReaderStateDto;
  page: number;
  spec: MagnifierSpec;
  sourcePoint: { x: number; y: number };
  placement: { left: number; top: number };
  /** 与主视图共用同一套图像调整（READ-20 要求颜色一致）。 */
  filters?: string;
}

export function Magnifier({
  state,
  page,
  spec,
  sourcePoint,
  placement,
  filters = "",
}: MagnifierProps) {
  const circle = spec.shape !== "rect";
  return (
    <img
      data-testid="magnifier"
      className={styles.magnifier}
      src={magnifierTileUrl(state, page, sourcePoint, spec, filters)}
      alt="放大镜"
      style={{
        left: placement.left,
        top: placement.top,
        width: spec.width,
        height: spec.height,
        borderRadius: circle ? "50%" : 8,
        border: spec.shape === "ring" ? "4px solid var(--cs-accent, #4c8dff)" : "2px solid #fff",
      }}
    />
  );
}
