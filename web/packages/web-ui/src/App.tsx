// WebUI 主体（M7-5）：配对 → 网格 → 阅读器 → 进度回写。
//
// 数据来源：`@comic-suite/ipc` 的 HTTP 适配层（comic-server 的 /api/*）。
// 消费方：手机/平板浏览器。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { createHttpAdapter, type ComicRowDto, type HttpAdapter } from "@comic-suite/ipc";
import { useI18n } from "@comic-suite/ui";

import { clampPage, pinchScale, swipeDirection, tapZone, toggleScale } from "./reader";

interface AppProps {
  /** 单测注入。 */
  adapter?: HttpAdapter;
}

export function App({ adapter: injected }: AppProps) {
  const { t } = useI18n();
  const adapter = useMemo(
    () => injected ?? createHttpAdapter({ baseUrl: serverFromLocation() }),
    [injected],
  );
  const [paired, setPaired] = useState(adapter.token !== null);
  const [code, setCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [library, setLibrary] = useState<{ name: string; comicCount: number } | null>(null);
  const [comics, setComics] = useState<ComicRowDto[]>([]);
  const [openComic, setOpenComic] = useState<ComicRowDto | null>(null);
  const [page, setPage] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);
  const touchStart = useRef<{ x: number; y: number } | null>(null);
  /** 捏合与双击缩放（M7-6）。 */
  const [scale, setScale] = useState(1);
  const pinchStart = useRef<{ distance: number; scale: number } | null>(null);
  const lastTap = useRef(0);

  const load = useCallback(async () => {
    try {
      const [info, rows] = await Promise.all([adapter.library(), adapter.comics({ limit: 200 })]);
      setLibrary(info);
      setComics(rows);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }, [adapter]);

  useEffect(() => {
    if (paired) void load();
  }, [load, paired]);

  const startReading = useCallback(
    async (comic: ComicRowDto) => {
      setOpenComic(comic);
      setPage(0);
      setScale(1);
      try {
        const progress = await adapter.progress(comic.id);
        setPage(clampPage(progress.page - 1, progress.pageCount));
      } catch {
        // 没有进度记录时从第一页开始
      }
    },
    [adapter],
  );

  /** 翻页 + 回写进度（服务端会做「页码取较大值」的合并）。 */
  const goTo = useCallback(
    async (target: number) => {
      if (openComic === null) return;
      const next = clampPage(target, openComic.pageCount);
      setPage(next);
      setScale(1);
      try {
        const progress = await adapter.saveProgress(openComic.id, next + 1);
        if (!progress.accepted) {
          setNotice(t("web.reader.kept_newer", { page: progress.page }));
        } else {
          setNotice(null);
        }
      } catch {
        // 回写失败不打断阅读
      }
    },
    [adapter, openComic, t],
  );

  if (!paired) {
    return (
      <main className="pairing" data-testid="pairing">
        <h1>{t("web.title")}</h1>
        <p>{t("web.pairing.hint")}</p>
        <input
          inputMode="numeric"
          aria-label={t("web.pairing.code")}
          value={code}
          onChange={(event) => setCode(event.target.value)}
        />
        <button
          type="button"
          onClick={() => {
            void (async () => {
              try {
                await adapter.pair(code);
                setError(null);
                setPaired(true);
              } catch (cause) {
                setError(cause instanceof Error ? cause.message : String(cause));
              }
            })();
          }}
        >
          {t("web.pairing.submit")}
        </button>
        {error ? <p className="error">{error}</p> : null}
      </main>
    );
  }

  if (openComic !== null) {
    return (
      <main
        className="reader"
        data-testid="reader"
        onTouchStart={(event) => {
          if (event.touches.length === 2) {
            const [first, second] = [event.touches[0], event.touches[1]];
            if (first !== undefined && second !== undefined) {
              pinchStart.current = {
                distance: Math.hypot(first.clientX - second.clientX, first.clientY - second.clientY),
                scale,
              };
            }
            return;
          }
          const touch = event.touches[0];
          touchStart.current = touch === undefined ? null : { x: touch.clientX, y: touch.clientY };
        }}
        onTouchMove={(event) => {
          const start = pinchStart.current;
          if (start === null || event.touches.length !== 2) return;
          const [first, second] = [event.touches[0], event.touches[1]];
          if (first === undefined || second === undefined) return;
          const distance = Math.hypot(first.clientX - second.clientX, first.clientY - second.clientY);
          setScale(pinchScale(start.distance, distance, start.scale));
        }}
        onTouchEnd={(event) => {
          if (pinchStart.current !== null && event.touches.length < 2) {
            pinchStart.current = null;
          }
          const start = touchStart.current;
          const touch = event.changedTouches[0];
          touchStart.current = null;
          if (start === null || touch === undefined) return;
          const direction = swipeDirection(start, { x: touch.clientX, y: touch.clientY }, window.innerWidth);
          if (direction === "next") void goTo(page + 1);
          if (direction === "prev") void goTo(page - 1);
        }}
        onClick={(event) => {
          // 双击：1 倍 ↔ 2 倍（M7-6）；单指缩放到 1 倍时为普通翻页
          const now = Date.now();
          if (now - lastTap.current < 300) {
            lastTap.current = 0;
            setScale((current) => toggleScale(current));
            return;
          }
          lastTap.current = now;
          if (scale > 1) return;
          const zone = tapZone(event.clientX, window.innerWidth);
          if (zone === "next") void goTo(page + 1);
          if (zone === "prev") void goTo(page - 1);
        }}
      >
        <img
          src={adapter.pageUrl(openComic.id, page, Math.round(window.innerWidth * window.devicePixelRatio))}
          alt={t("web.reader.page_alt", { page: page + 1 })}
          style={{ transform: `scale(${scale})`, transition: "transform 120ms ease-out" }}
        />
        <div className="hud">
          <button type="button" onClick={() => setOpenComic(null)}>
            {t("web.reader.back")}
          </button>
          <span data-testid="page-indicator">
            {t("web.reader.page_indicator", { page: page + 1, total: openComic.pageCount })}
          </span>
        </div>
        {notice ? <div className="notice">{notice}</div> : null}
      </main>
    );
  }

  return (
    <main className="library" data-testid="library">
      <header>
        <strong>{library?.name ?? "…"}</strong>
        <span>{t("web.library.comics", { count: comics.length })}</span>
      </header>
      {error ? <p className="error">{error}</p> : null}
      <div className="grid">
        {comics.map((comic) => (
          <button
            key={comic.id}
            type="button"
            className="card"
            data-testid="web-comic"
            onClick={() => void startReading(comic)}
          >
            <img src={adapter.coverUrl(comic.id)} alt="" loading="lazy" />
            <span className="title">{comic.series ? `${comic.series} ${comic.number}` : comic.fileName}</span>
            <span className="progress">
              {comic.read
                ? t("web.library.read")
                : t("web.library.page", { page: comic.currentPage })}
            </span>
          </button>
        ))}
      </div>
    </main>
  );
}

/** 服务器地址：默认同源；`?server=http://192.168.1.8:8737` 可指定。 */
function serverFromLocation(): string {
  const params = new URLSearchParams(window.location.search);
  const server = params.get("server");
  return server ?? window.location.origin;
}
