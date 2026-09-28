import { render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { PdfView, fitScale, type PdfDocumentLike } from "./PdfView";

/** 假 PDF 文档：记录每页的渲染次数。 */
function fakeDocument(pages: number) {
  const rendered: number[] = [];
  const document: PdfDocumentLike = {
    numPages: pages,
    async getPage(page: number) {
      return {
        getViewport: ({ scale }: { scale: number }) => ({
          width: 600 * scale,
          height: 800 * scale,
        }),
        render: () => {
          rendered.push(page);
          return { promise: Promise.resolve(), cancel: () => undefined };
        },
      };
    },
    async destroy() {
      return;
    },
  };
  return { document, rendered };
}

describe("PdfView", () => {
  // jsdom 没有 canvas 实现：给 2D 上下文打桩，让渲染路径可测
  beforeEach(() => {
    const context = {
      setTransform: () => undefined,
      clearRect: () => undefined,
      drawImage: () => undefined,
    } as unknown as CanvasRenderingContext2D;
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context);
  });

  it("fits the page into the container", () => {
    expect(fitScale({ width: 600, height: 800 }, { width: 300, height: 800 })).toBeCloseTo(0.5);
    expect(fitScale({ width: 600, height: 800 }, { width: 0, height: 0 })).toBe(1);
  });

  it("loads the document, reports page count and renders the current page", async () => {
    const { document, rendered } = fakeDocument(3);
    const onDocumentLoaded = vi.fn();
    render(
      <PdfView
        rawUrl="comic://raw/f%3Apdf%3A10"
        page={1}
        onDocumentLoaded={onDocumentLoaded}
        loadDocument={async () => document}
      />,
    );

    await waitFor(() => {
      expect(onDocumentLoaded).toHaveBeenCalledWith(3);
    });
    expect(screen.getByTestId("pdf-canvas")).toBeInTheDocument();
    await waitFor(() => {
      expect(rendered).toContain(1);
    });
  });

  it("renders the requested page when the page prop changes", async () => {
    const { document, rendered } = fakeDocument(5);
    const { rerender } = render(
      <PdfView
        rawUrl="comic://raw/f%3Apdf%3A10"
        page={1}
        onDocumentLoaded={() => undefined}
        loadDocument={async () => document}
      />,
    );
    await waitFor(() => {
      expect(rendered).toContain(1);
    });

    rerender(
      <PdfView
        rawUrl="comic://raw/f%3Apdf%3A10"
        page={4}
        onDocumentLoaded={() => undefined}
        loadDocument={async () => document}
      />,
    );
    await waitFor(() => {
      expect(rendered).toContain(4);
    });
  });

  it("falls back to the native viewer when pdf.js cannot load", async () => {
    render(
      <PdfView
        rawUrl="comic://raw/f%3Apdf%3A10"
        page={1}
        onDocumentLoaded={() => undefined}
        loadDocument={async () => {
          throw new Error("worker 不可用");
        }}
      />,
    );
    const fallback = await screen.findByTestId("pdf-viewer");
    expect(fallback).toHaveAttribute("src", "comic://raw/f%3Apdf%3A10");
  });
});
