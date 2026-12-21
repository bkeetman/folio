export function imagePlacement(sw: number, sh: number, tw: number, th: number, mode: "fit" | "crop") {
  if (![sw, sh, tw, th].every(v => Number.isFinite(v) && v > 0)) throw new Error("invalid_image");
  const scale = mode === "fit" ? Math.min(tw / sw, th / sh) : Math.max(tw / sw, th / sh);
  return { x: (tw - sw * scale) / 2, y: (th - sh * scale) / 2, width: sw * scale, height: sh * scale };
}

export { designs } from "./sleep-screen-designs";

export type SleepExportRequest = { folder: string; name: string; bytes: number[]; kobo: boolean };
export type ConflictChoice = "replace" | "rename" | "cancel";
export function resolveSleepConflict(request: SleepExportRequest | null, choice: ConflictChoice) {
  if (choice === "replace" && request) return { kind: "export", request: { ...request, replace: true } } as const;
  return { kind: choice === "rename" ? "rename" : "cancel" } as const;
}
