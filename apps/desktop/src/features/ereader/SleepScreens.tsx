import { Upload, Check } from "lucide-react";
import { useEffect, useReducer, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke, listen, open } from "../../platform/native";
import { screenSizes } from "./sleep-screen-designs";
import { Input } from "../../components/ui/Input";
import { Button } from "../../components/ui/Button";
import type { EReaderDevice } from "../../types/library";
import {
  checkSleepImport, designs, imagePlacement, isSleepPreviewReady, MAX_IMPORT_BYTES, resolveSleepConflict, sleepDestinationPreview,
  sleepExportHeaders, sleepPreviewReducer, type ConflictChoice, type SleepExportRequest,
} from "./sleep-screen-model";

function toDataUrl(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(reader.error ?? new Error("invalid_image"));
    reader.readAsDataURL(blob);
  });
}

/** Header-checks the bytes, then encodes them for the preview; throws `invalid_image`/`too_large`. */
async function importBytes(bytes: Uint8Array<ArrayBuffer>) {
  const check = checkSleepImport(bytes);
  if (!check.ok) throw new Error(check.error);
  return toDataUrl(new Blob([bytes], { type: check.type }));
}

function importErrorKey(error: unknown) {
  return `sleep.${(error instanceof Error ? error.message : error) === "too_large" ? "too_large" : "invalid_image"}`;
}

export function SleepScreens({ device }: { device: EReaderDevice | null }) {
  const { t } = useTranslation();
  const [preview, dispatch] = useReducer(sleepPreviewReducer, { source: designs[0], importing: 0, rendered: null });
  const source = preview.source;
  const [mode, setMode] = useState<"fit" | "crop">("fit");
  const [size, setSize] = useState("1072x1448");
  const [name, setName] = useState("folio-sleep");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [conflict, setConflict] = useState<SleepExportRequest | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (conflict) dialog.current?.showModal();
    else dialog.current?.close();
  }, [conflict]);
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
        const grey = Math.round((pixels.data[i] * .299 + pixels.data[i + 1] * .587 + pixels.data[i + 2] * .114) / 17) * 17;
        pixels.data[i] = pixels.data[i + 1] = pixels.data[i + 2] = grey;
      }
      ctx.putImageData(pixels, 0, 0); dispatch({ type: "rendered", source, mode, size });
    };
    image.onerror = () => { if (!cancelled) setMessage(t("sleep.invalid_image")); };
    image.src = source;
    return () => { cancelled = true; };
  }, [source, mode, size, t]);
  useEffect(() => {
    let disposed = false;
    const subscription = listen<{ paths: string[] }>("tauri://drag-drop", async event => {
      if (!panel.current?.open || busy || conflict || !event.payload.paths[0]) return;
      dispatch({ type: "importStarted" });
      try {
        const buffer = await invoke<ArrayBuffer>("read_sleep_image", { path: event.payload.paths[0] });
        const dataUrl = await importBytes(new Uint8Array(buffer));
        if (!disposed) setMessage("");
        dispatch({ type: "importSucceeded", source: dataUrl });
      } catch (error) {
        dispatch({ type: "importFailed" });
        if (!disposed) setMessage(t(importErrorKey(error)));
      }
    }).catch(() => () => undefined);
    return () => { disposed = true; void subscription.then(unlisten => unlisten()).catch(() => undefined); };
  }, [busy, conflict, t]);
  async function importImage(file?: File) {
    if (!file) return;
    if (!["image/png", "image/jpeg"].includes(file.type) || file.size > MAX_IMPORT_BYTES) { setMessage(t("sleep.invalid_image")); return; }
    setMessage("");
    dispatch({ type: "importStarted" });
    try {
      dispatch({ type: "importSucceeded", source: await importBytes(new Uint8Array(await file.arrayBuffer())) });
    } catch (error) {
      dispatch({ type: "importFailed" });
      setMessage(t(importErrorKey(error)));
    }
  }
  async function writeImage(request: SleepExportRequest, replace = false) {
    setBusy(true); setMessage("");
    try {
      const path = await invoke<string>("export_sleep_screen", request.bytes, { headers: sleepExportHeaders(request, replace) });
      setMessage(t("sleep.saved", { path }));
    } catch (error) {
      const key = String(error instanceof Error ? error.message : error);
      if (key === "conflict" && !replace) setConflict(request);
      else setMessage(t(`sleep.${["invalid_name", "invalid_image", "write_failed"].includes(key) ? key : "unavailable"}`));
    } finally { setBusy(false); }
  }
  async function exportImage(kobo: boolean) {
    setBusy(true); setMessage("");
    try {
      const folder = kobo ? device?.mountPath : await open({ directory: true, multiple: false });
      if (typeof folder !== "string" || !canvas.current) return;
      const blob = await new Promise<Blob | null>(resolve => canvas.current!.toBlob(resolve, "image/png"));
      if (!blob) throw new Error("invalid_image");
      await writeImage({ folder, name, bytes: new Uint8Array(await blob.arrayBuffer()), kobo });
    } catch { setMessage(t("sleep.unavailable")); }
    finally { setBusy(false); }
  }
  function chooseConflict(choice: ConflictChoice) {
    const decision = resolveSleepConflict(conflict, choice);
    dialog.current?.close();
    setConflict(null);
    if (decision.kind === "export") void writeImage(decision.request, decision.request.replace);
    if (decision.kind === "rename") requestAnimationFrame(() => { nameInput.current?.focus(); nameInput.current?.select(); });
  }
  const ready = isSleepPreviewReady(preview, mode, size);
  const controlClass = "h-9 w-full rounded-md border border-[var(--app-border-soft)] bg-[var(--app-surface)] px-3 text-sm text-[var(--app-ink)] focus:outline-none focus:ring-2 focus:ring-[var(--app-accent)]";
  return <details ref={panel} className="mx-4 my-3 rounded-lg border border-[var(--app-border)] bg-[var(--app-panel)]">
    <summary className="cursor-pointer rounded-lg px-4 py-3 text-sm font-semibold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--app-accent)]">{t("sleep.title")}</summary>
    <div className="border-t border-[var(--app-border)] p-4">
      <p className="mb-4 max-w-3xl text-sm text-[var(--app-ink-muted)]">{t("sleep.caveat")}</p>
      <fieldset disabled={busy || !!conflict} className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_240px]">
        <div className="space-y-4">
          <div className="grid grid-cols-5 gap-2" role="group" aria-label={t("sleep.design")}>
            {designs.map((design, i) => <button key={design} type="button" aria-label={`${t("sleep.design")} ${i + 1}`} aria-pressed={source === design}
              className={`relative rounded-lg border-2 p-2 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--app-accent)] focus-visible:ring-offset-2 ${source === design ? "border-[var(--app-accent)] bg-[var(--app-accent)]/10" : "border-[var(--app-border)] bg-[var(--app-surface)] hover:border-[var(--app-accent)]"}`}
              onClick={() => dispatch({ type: "select", source: design })}>
              <img src={design} alt="" className="mx-auto h-28 max-w-full rounded-sm" />
              {source === design && <Check aria-hidden="true" className="absolute right-1 top-1 h-4 w-4 rounded-full bg-[var(--app-accent)] text-white" />}
            </button>)}
          </div>
          <div className="flex flex-wrap items-center gap-3 rounded-lg border border-dashed border-[var(--app-border)] bg-[var(--app-surface)] p-4"
            onDragOver={e => e.preventDefault()} onDrop={e => { e.preventDefault(); if (!busy && !conflict) void importImage(e.dataTransfer.files[0]); }}>
            <Upload aria-hidden="true" className="h-5 w-5 text-[var(--app-ink-muted)]" />
            <p className="flex-1 text-sm text-[var(--app-ink-muted)]">{t("sleep.import")}</p>
            <input ref={fileInput} className="hidden" type="file" accept="image/png,image/jpeg" aria-label={t("sleep.chooseImage")} onChange={e => { void importImage(e.target.files?.[0]); e.target.value = ""; }} />
            <Button variant="outline" onClick={() => fileInput.current?.click()}>{t("sleep.chooseImage")}</Button>
          </div>
          <div className="grid max-w-xl grid-cols-[120px_minmax(0,1fr)] items-center gap-x-4 gap-y-3 text-sm">
            <label htmlFor="sleep-size">{t("sleep.size")}</label>
            <select id="sleep-size" className={controlClass} value={size} onChange={e => setSize(e.target.value)}>{screenSizes.map(s => <option key={s}>{s}</option>)}</select>
            <label htmlFor="sleep-layout">{t("sleep.layout")}</label>
            <select id="sleep-layout" className={controlClass} value={mode} onChange={e => setMode(e.target.value as "fit" | "crop")}><option value="fit">{t("sleep.fit")}</option><option value="crop">{t("sleep.crop")}</option></select>
            <label htmlFor="sleep-name">{t("sleep.name")}</label>
            <div className="flex items-center gap-2"><Input ref={nameInput} id="sleep-name" value={name} onChange={e => setName(e.target.value)} /><span className="text-[var(--app-ink-muted)]">.png</span></div>
          </div>
          <p className="break-all rounded-md bg-[var(--app-surface)] p-3 text-xs text-[var(--app-ink-muted)]">{device?.isConnected ? sleepDestinationPreview(device.mountPath, name) : t("sleep.manualHint")}</p>
          <div className="flex flex-wrap gap-2">
            <Button variant="primary" disabled={busy || !ready || !device?.isConnected} onClick={() => void exportImage(true)}>{t(busy ? "sleep.working" : "sleep.device")}</Button>
            <Button variant="outline" disabled={busy || !ready} onClick={() => void exportImage(false)}>{t("sleep.manual")}</Button>
          </div>
        </div>
        <figure className="flex flex-col items-center gap-3 rounded-lg bg-[var(--app-surface)] p-4">
          <canvas ref={canvas} aria-label={t("sleep.preview")} className="h-64 max-w-full border border-[var(--app-border)] object-contain shadow-sm" />
          <figcaption className="text-xs text-[var(--app-ink-muted)]">{t("sleep.preview")}</figcaption>
        </figure>
      </fieldset>
      {message && <p role="status" className="mt-4 rounded-md border border-[var(--app-border)] p-3 text-sm">{message}</p>}
    </div>
    <dialog ref={dialog} onCancel={() => chooseConflict("cancel")} aria-labelledby="sleep-conflict-title" className="w-full max-w-md rounded-lg border border-[var(--app-border)] bg-[var(--app-panel)] p-5 text-[var(--app-ink)] shadow-xl backdrop:bg-black/40">
      <h2 id="sleep-conflict-title" className="text-lg font-semibold">{t("sleep.replaceTitle")}</h2>
      <p className="my-3 text-sm text-[var(--app-ink-muted)]">{t("sleep.replaceHint", { name: `${conflict?.name ?? ""}.png` })}</p>
      <div className="flex flex-wrap justify-end gap-2">
        <Button variant="ghost" onClick={() => chooseConflict("cancel")}>{t("sleep.cancel")}</Button>
        <Button variant="outline" autoFocus onClick={() => chooseConflict("rename")}>{t("sleep.rename")}</Button>
        <Button variant="danger" onClick={() => chooseConflict("replace")}>{t("sleep.replace")}</Button>
      </div>
    </dialog>
  </details>;
}
