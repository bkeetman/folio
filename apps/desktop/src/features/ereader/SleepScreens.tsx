import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke, listen, open } from "../../platform/native";
import { Button } from "../../components/ui/Button";
import type { EReaderDevice } from "../../types/library";
import { designs, imagePlacement } from "./sleep-screen-model";

export function SleepScreens({ device }: { device: EReaderDevice | null }) {
  const { t } = useTranslation();
  const [source, setSource] = useState(designs[0]);
  const [mode, setMode] = useState<"fit" | "crop">("fit");
  const [size, setSize] = useState("1072x1448");
  const [name, setName] = useState("folio-sleep");
  const [busy, setBusy] = useState(false);
  const [ready, setReady] = useState(false);
  const [message, setMessage] = useState("");
  const panel = useRef<HTMLDetailsElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let cancelled = false;
    const image = new Image();
    image.onload = () => {
      if (cancelled || !canvas.current) return;
      const [width, height] = size.split("x").map(Number);
      const c = canvas.current;
      c.width = width; c.height = height;
      const ctx = c.getContext("2d");
      if (!ctx) return;
      ctx.fillStyle = "white"; ctx.fillRect(0, 0, width, height);
      const p = imagePlacement(image.width, image.height, width, height, mode);
      ctx.drawImage(image, p.x, p.y, p.width, p.height);
      const pixels = ctx.getImageData(0, 0, width, height);
      for (let i = 0; i < pixels.data.length; i += 4) {
        const grey = Math.round(pixels.data[i] * .299 + pixels.data[i + 1] * .587 + pixels.data[i + 2] * .114);
        pixels.data[i] = pixels.data[i + 1] = pixels.data[i + 2] = grey;
      }
      ctx.putImageData(pixels, 0, 0); setReady(true);
    };
    image.onerror = () => { if (!cancelled) setMessage(t("sleep.invalid_image")); };
    image.src = source;
    return () => { cancelled = true; };
  }, [source, mode, size, t]);
  useEffect(() => {
    let disposed = false;
    const subscription = listen<{ paths: string[] }>("tauri://drag-drop", async event => {
      if (!panel.current?.open || busy || !event.payload.paths[0]) return;
      setReady(false);
      try {
        const bytes = await invoke<number[]>("read_sleep_image", { path: event.payload.paths[0] });
        if (disposed) return;
        const reader = new FileReader();
        reader.onload = () => { if (!disposed) setSource(String(reader.result)); };
        reader.readAsDataURL(new Blob([new Uint8Array(bytes)], { type: bytes[0] === 137 ? "image/png" : "image/jpeg" }));
      } catch { if (!disposed) setMessage(t("sleep.invalid_image")); }
    }).catch(() => () => undefined);
    return () => { disposed = true; void subscription.then(unlisten => unlisten()).catch(() => undefined); };
  }, [busy, t]);
  function importImage(file?: File) {
    if (!file) return;
    if (!["image/png", "image/jpeg"].includes(file.type) || file.size > 32 * 1024 * 1024) { setMessage(t("sleep.invalid_image")); return; }
    setReady(false); setMessage("");
    const reader = new FileReader();
    reader.onload = () => { if (source === String(reader.result)) setReady(true); else setSource(String(reader.result)); };
    reader.onerror = () => setMessage(t("sleep.invalid_image"));
    reader.readAsDataURL(file);
  }
  async function exportImage(kobo: boolean) {
    setBusy(true); setMessage("");
    try {
      const folder = kobo ? device?.mountPath : await open({ directory: true, multiple: false });
      if (typeof folder !== "string" || !canvas.current) return;
      const blob = await new Promise<Blob | null>(resolve => canvas.current!.toBlob(resolve, "image/png"));
      if (!blob) throw new Error("invalid_image");
      const path = await invoke<string>("export_sleep_screen", { folder, name, bytes: Array.from(new Uint8Array(await blob.arrayBuffer())), kobo });
      setMessage(t("sleep.saved", { path }));
    } catch (error) {
      const key = String(error instanceof Error ? error.message : error);
      setMessage(t(`sleep.${["conflict", "invalid_name", "invalid_image", "write_failed"].includes(key) ? key : "unavailable"}`));
    } finally { setBusy(false); }
  }
  return <details ref={panel} className="mx-4 my-3 rounded border p-3">
    <summary className="cursor-pointer font-medium">{t("sleep.title")}</summary>
    <p className="my-2 text-sm text-[var(--app-text-muted)]">{t("sleep.caveat")}</p>
    <fieldset disabled={busy} className="flex flex-wrap gap-4" onDragOver={e => e.preventDefault()} onDrop={e => { e.preventDefault(); if (!busy) importImage(e.dataTransfer.files[0]); }}>
      <div className="flex flex-col gap-3">
        <div className="flex gap-2">{designs.map((design, i) => <button key={design} aria-label={`${t("sleep.design")} ${i + 1}`} aria-pressed={source === design} onClick={() => { if (source !== design) { setReady(false); setSource(design); } }}><img src={design} alt="" className={`h-20 border ${source === design ? "border-black" : "border-transparent"}`} /></button>)}</div>
        <label>{t("sleep.import")}<input type="file" accept="image/png,image/jpeg" onChange={e => importImage(e.target.files?.[0])} /></label>
        <label>{t("sleep.size")} <select value={size} onChange={e => { setReady(false); setSize(e.target.value); }}>{["600x800", "758x1024", "1072x1448", "1264x1680", "1404x1872", "1440x1920"].map(s => <option key={s}>{s}</option>)}</select></label>
        <label>{t("sleep.layout")} <select value={mode} onChange={e => { setReady(false); setMode(e.target.value as "fit" | "crop"); }}><option value="fit">{t("sleep.fit")}</option><option value="crop">{t("sleep.crop")}</option></select></label>
        <label>{t("sleep.name")} <input value={name} onChange={e => setName(e.target.value)} />.png</label>
        <p className="max-w-md break-all text-sm">{device?.isConnected ? `${device.mountPath}/.kobo/screensaver/${name}.png` : t("sleep.manualHint")}</p>
        <Button disabled={busy || !ready || !device?.isConnected} onClick={() => void exportImage(true)}>{t("sleep.device")}</Button>
        <Button disabled={busy || !ready} onClick={() => void exportImage(false)}>{t(busy ? "sleep.working" : "sleep.manual")}</Button>
      </div>
      <canvas ref={canvas} aria-label={t("sleep.preview")} className="h-64 max-w-full border object-contain" />
    </fieldset>
    {message && <p role="status" className="mt-3 text-sm">{message}</p>}
  </details>;
}
