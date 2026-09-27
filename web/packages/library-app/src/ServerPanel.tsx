// 服务器设置（M7-7）：绑定/端口/配对开关 + 手机访问地址 + 二维码。
//
// 数据来源：`serverBind` / `serverPort` / `serverPairingRequired` 设置与局域网地址推断。
// 消费方：信息面板「服务器（手机阅读）」区块。
import { useEffect, useState } from "react";

import { useI18n } from "@comic-suite/ui";
import QRCode from "qrcode";

import styles from "./library.module.css";

export interface ServerPanelProps {
  bind: string;
  port: number;
  pairingRequired: boolean;
  /** 本机局域网 IPv4（拿不到时用 127.0.0.1 兜底）。 */
  lanAddress: string;
  onSetBind: (bind: string) => void;
  onSetPort: (port: number) => void;
  onSetPairingRequired: (required: boolean) => void;
}

/** 手机访问地址：绑定 0.0.0.0 时用局域网 IP，否则用绑定的地址。 */
export function serverUrl(bind: string, port: number, lanAddress: string): string {
  const host = bind.trim() === "" || bind.trim() === "0.0.0.0" ? lanAddress : bind.trim();
  return `http://${host}:${port}/`;
}

export function ServerPanel({
  bind,
  port,
  pairingRequired,
  lanAddress,
  onSetBind,
  onSetPort,
  onSetPairingRequired,
}: ServerPanelProps) {
  const { t } = useI18n();
  const [draftBind, setDraftBind] = useState(bind);
  const [draftPort, setDraftPort] = useState(String(port));
  const [qr, setQr] = useState<string | null>(null);
  const url = serverUrl(bind, port, lanAddress);

  useEffect(() => {
    setDraftBind(bind);
  }, [bind]);
  useEffect(() => {
    setDraftPort(String(port));
  }, [port]);

  // 二维码随地址变化重算（纯本地生成，不联网）
  useEffect(() => {
    let cancelled = false;
    void QRCode.toDataURL(url, { margin: 1, width: 160 })
      .then((data) => {
        if (!cancelled) setQr(data);
      })
      .catch(() => {
        if (!cancelled) setQr(null);
      });
    return () => {
      cancelled = true;
    };
  }, [url]);

  return (
    <div className={styles.inspectorBlock} data-testid="server-panel">
      <div className={styles.inspectorLabel}>{t("library.server.section")}</div>
      <label className={styles.inspectorValue}>
        <span>{t("library.server.bind")}</span>
        <input
          aria-label={t("library.server.bind")}
          className={styles.inspectorInput}
          value={draftBind}
          onChange={(event) => setDraftBind(event.target.value)}
          onBlur={() => onSetBind(draftBind.trim())}
        />
      </label>
      <label className={styles.inspectorValue}>
        <span>{t("library.server.port")}</span>
        <input
          aria-label={t("library.server.port")}
          className={styles.inspectorInput}
          inputMode="numeric"
          value={draftPort}
          onChange={(event) => setDraftPort(event.target.value)}
          onBlur={() => {
            const parsed = Number.parseInt(draftPort, 10);
            if (Number.isFinite(parsed) && parsed >= 0 && parsed <= 65535) onSetPort(parsed);
            else setDraftPort(String(port));
          }}
        />
      </label>
      <label className={styles.inspectorValue}>
        <input
          type="checkbox"
          aria-label={t("library.server.pairing")}
          checked={pairingRequired}
          onChange={(event) => onSetPairingRequired(event.target.checked)}
        />
        <span> {t("library.server.pairing")}</span>
      </label>
      <div className={styles.inspectorValue} data-testid="server-url">
        {t("library.server.url", { url })}
      </div>
      {qr !== null ? (
        <img className={styles.serverQr} src={qr} alt="" data-testid="server-qr" />
      ) : null}
      <p className={styles.dialogHint}>{t("library.server.hint")}</p>
    </div>
  );
}
