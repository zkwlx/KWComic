// PDF 渲染（M2-14）：pdf.js 画布渲染，支持页码跳转与进度回报。
//
// 数据来源：`comic://raw/<key>` 的原始字节（raw-only 会话）。
// 消费方：`App` 在 `session.rawOnly` 时渲染；页码变化由 App 做防抖进度写回。
// 说明：pdf.js 加载失败（例如浏览器模式没有 worker）时回退到 WebView 原生查看器。
import { useEffect, useRef, useState } from "react";

import styles from "./reader.module.css";

/** 最小化的 pdf.js 文档接口（便于单测注入假实现）。 */
export interface PdfDocumentLike {
  numPages: number;
  getPage(page: number): Promise<PdfPageLike>;
  destroy(): Promise<void>;
}

export interface PdfPageLike {
  getViewport(options: { scale: number }): { width: number; height: number };
  render(options: {
    canvasContext: CanvasRenderingContext2D;
    viewport: { width: number; height: number };
  }): { promise: Promise<void>; cancel(): void };
}

export type PdfLoader = (url: string) => Promise<PdfDocumentLike>;

export interface PdfViewProps {
  rawUrl: string;
  /** 1 起的页码。 */
  page: number;
  /** 文档加载完成后回报总页数。 */
  onDocumentLoaded: (pageCount: number) => void;
  /** 渲染完成（App 用于结束加载态/日志）。 */
  onRendered?: (page: number) => void;
  /** 可注入的加载器（单测用；默认调用 pdf.js）。 */
  loadDocument?: PdfLoader;
}

/** 计算适配容器的缩放（整页 contain）。 */
export function fitScale(
  original: { width: number; height: number },
  container: { width: number; height: number },
): number {
  if (original.width <= 0 || original.height <= 0 || container.width <= 0 || container.height <= 0) {
    return 1;
  }
  return Math.min(container.width / original.width, container.height / original.height);
}

/** 默认加载器：动态 import pdf.js（浏览器/桌面端；单测可注入替身）。 */
export const loadPdfDocument: PdfLoader = async (url) => {
  const pdfjs = await import("pdfjs-dist");
  // worker 交给 Vite 打包成同源资源
  pdfjs.GlobalWorkerOptions.workerSrc = new URL(
    "pdfjs-dist/build/pdf.worker.min.mjs",
    import.meta.url,
  ).toString();
  const task = pdfjs.getDocument({ url });
  return (await task.promise) as unknown as PdfDocumentLike;
};

export function PdfView({
  rawUrl,
  page,
  onDocumentLoaded,
  onRendered,
  loadDocument = loadPdfDocument,
}: PdfViewProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const documentRef = useRef<PdfDocumentLike | null>(null);
  const [pageCount, setPageCount] = useState<number | null>(null);
  const [failed, setFailed] = useState(false);
  const [renderTick, setRenderTick] = useState(0);

  // 加载文档（rawUrl 变化时重新加载）
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const document = await loadDocument(rawUrl);
        if (cancelled) {
          await document.destroy();
          return;
        }
        documentRef.current = document;
        setPageCount(document.numPages);
        onDocumentLoaded(document.numPages);
        setRenderTick((tick) => tick + 1);
      } catch {
        if (!cancelled) setFailed(true);
      }
    })();
    return () => {
      cancelled = true;
      const document = documentRef.current;
      documentRef.current = null;
      if (document) void document.destroy();
    };
  }, [loadDocument, onDocumentLoaded, rawUrl]);

  // 渲染当前页（页码 / 容器尺寸 / 文档加载完成都会触发）
  useEffect(() => {
    const document = documentRef.current;
    const canvas = canvasRef.current;
    const container = containerRef.current;
    if (!document || !canvas || !container || pageCount === null) return;
    let cancelled = false;
    let task: { promise: Promise<void>; cancel(): void } | null = null;

    void (async () => {
      try {
        const target = Math.min(Math.max(page, 1), pageCount);
        const pdfPage = await document.getPage(target);
        if (cancelled) return;
        const base = pdfPage.getViewport({ scale: 1 });
        const scale = fitScale(
          { width: base.width, height: base.height },
          {
            width: container.clientWidth || 800,
            height: container.clientHeight || 1000,
          },
        );
        const viewport = pdfPage.getViewport({ scale });
        const ratio = window.devicePixelRatio || 1;
        canvas.width = Math.round(viewport.width * ratio);
        canvas.height = Math.round(viewport.height * ratio);
        canvas.style.width = `${Math.round(viewport.width)}px`;
        canvas.style.height = `${Math.round(viewport.height)}px`;
        const context = canvas.getContext("2d");
        if (!context) return;
        context.setTransform(ratio, 0, 0, ratio, 0, 0);
        task = pdfPage.render({ canvasContext: context, viewport });
        await task.promise;
        if (!cancelled) onRendered?.(target);
      } catch {
        // 渲染被取消或页面缺失：保持上一页画面
      }
    })();

    return () => {
      cancelled = true;
      task?.cancel();
    };
  }, [onRendered, page, pageCount, renderTick]);

  if (failed) {
    // 回退：WebView 原生 PDF 查看器（自带翻页与文本选择）
    return (
      <embed
        data-testid="pdf-viewer"
        className={styles.pdfViewer}
        src={rawUrl}
        type="application/pdf"
        title="PDF"
      />
    );
  }

  return (
    <div ref={containerRef} className={styles.pdfCanvasWrap} data-testid="pdf-canvas-wrap">
      <canvas ref={canvasRef} data-testid="pdf-canvas" className={styles.pdfCanvas} />
      {pageCount === null ? <p className={styles.pdfHint}>正在加载 PDF…</p> : null}
    </div>
  );
}
