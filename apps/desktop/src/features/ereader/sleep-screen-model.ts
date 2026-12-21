export function imagePlacement(sw: number, sh: number, tw: number, th: number, mode: "fit" | "crop") {
  if (![sw, sh, tw, th].every(v => Number.isFinite(v) && v > 0)) throw new Error("invalid_image");
  const scale = mode === "fit" ? Math.min(tw / sw, th / sh) : Math.max(tw / sw, th / sh);
  return { x: (tw - sw * scale) / 2, y: (th - sh * scale) / 2, width: sw * scale, height: sh * scale };
}

// Original geometric artwork authored for Folio; no external assets or fonts.
export const designs = [
  '<circle cx="300" cy="360" r="180" fill="black"/><circle cx="355" cy="305" r="160" fill="white"/>',
  '<path d="M0 650L200 250L400 650L500 400L600 650Z" fill="black"/><path d="M0 700H600M0 740H600" stroke="black" stroke-width="8"/>',
  Array.from({ length: 12 }, (_, i) => `<rect x="${60+i*20}" y="${140+i*20}" width="${480-i*40}" height="${620-i*40}" fill="none" stroke="black" stroke-width="4"/>`).join(""),
].map(body => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="600" height="800" viewBox="0 0 600 800"><rect width="600" height="800" fill="white"/>${body}</svg>`)}`);
