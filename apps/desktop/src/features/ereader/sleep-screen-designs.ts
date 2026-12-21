/** Original Folio artwork. Deterministic vector construction, no assets or fonts.
 * Pure black/white fills; tone comes from spacing, contours and line work.
 */
export const screenSizes = ["600x800", "758x1024", "1072x1448", "1264x1680", "1404x1872", "1440x1920", "1680x2240"] as const;
export const designCount = 10;
const repeat = (count: number, draw: (i: number) => string) => Array.from({ length: count }, (_, i) => draw(i)).join("");
const n = (value: number) => value.toFixed(1);

export function generateSleepDesign(index: number, width = 600, height = 800): string {
  if (!Number.isInteger(index) || index < 0 || index >= designCount || !Number.isInteger(width) || !Number.isInteger(height) || width < 1 || height < 1) throw new Error("invalid_design");
  const dark = index === 1 || index === 5 || index === 9;
  const ink = dark ? "white" : "black";
  const paper = dark ? "black" : "white";
  let body = "";
  switch (index) {
    case 0: // Solstice: concentric, slightly offset rings and a solid horizon.
    case 1:
      body = repeat(12, i => `<circle cx="300" cy="330" r="${48+i*14}"/>`) + `<path d="M80 540H520M80 555H520M80 585H520"/><circle cx="300" cy="664" r="5" fill="${ink}" stroke="none"/>`;
      break;
    case 2: // Atlas: nested contours around two asymmetric hilltops.
      body = repeat(23, i => {
        const d = repeat(97, j => {
          const angle = j / 96 * Math.PI * 2;
          const radius = 24 + i * 10 + 12 * Math.sin(angle * 3 + i * .12) + 8 * Math.cos(angle * 5);
          return `${j ? "L" : "M"}${n(300 + Math.cos(angle) * radius * .85)} ${n(395 + Math.sin(angle) * radius * 1.24)}`;
        });
        return `<path d="${d}Z"/>`;
      });
      break;
    case 3: // Herbarium: a single stem, paired lanceolate leaves, ample margins.
      body = `<path d="M280 680Q330 430 285 165"/>` + repeat(8, i => {
        const y = 235 + i * 48;
        const x = 290 + Math.sin(i / 3) * 17;
        const side = i % 2 ? -1 : 1;
        return `<path d="M${n(x)} ${y}Q${n(x+side*105)} ${y-95} ${n(x+side*125)} ${y-70}Q${n(x+side*115)} ${y+4} ${n(x)} ${y}Z" fill="${i % 3 === 0 ? ink : paper}"/><path d="M${n(x)} ${y}L${n(x+side*111)} ${y-65}"/>`;
      }) + `<path d="M210 695H390"/>`;
      break;
    case 4: // Stacks: hand-composed shelves with varied spines and spine rules.
      body = repeat(3, row => {
        const base = 270 + row * 175;
        return `<path d="M75 ${base}H525" stroke-width="6"/>` + repeat(9, i => {
          const x = 90 + i * 47;
          const h = 88 + ((i * 17 + row * 23) % 48);
          return `<rect x="${x}" y="${base-h}" width="34" height="${h}" rx="2" fill="${(i+row)%4===0 ? ink : paper}"/><path d="M${x+6} ${base-h+15}H${x+28}M${x+6} ${base-15}H${x+28}" stroke="${(i+row)%4===0 ? paper : ink}"/>`;
        });
      });
      break;
    case 5: // Night reading: open pages framed by a narrow arch, no text.
      body = `<path d="M125 655V300A175 175 0 0 1 475 300V655"/><circle cx="300" cy="245" r="36" fill="white" stroke="none"/><path d="M300 620Q220 570 155 590V390Q240 375 300 425Q360 375 445 390V590Q380 570 300 620ZM300 425V620"/>` + repeat(6, i => `<path d="M178 ${425+i*24}Q230 ${420+i*24} 278 ${452+i*24}M322 ${452+i*24}Q370 ${420+i*24} 422 ${425+i*24}"/>`);
      break;
    case 6: // Portico: successive rounded arches resting on a common plinth.
      body = repeat(9, i => `<path d="M${90+i*22} 650V${315+i*18}A${210-i*22} ${210-i*22} 0 0 1 ${510-i*22} ${315+i*18}V650"/>`) + `<path d="M75 666H525M75 680H525" stroke-width="4"/>`;
      break;
    case 7: // Woven: alternating quarter-circle tiles with a framed margin.
      body = `<rect x="82" y="112" width="436" height="576"/>` + repeat(6, row => repeat(4, col => {
        const x = 100+col*100; const y = 130+row*90;
        return `<g transform="translate(${x} ${y})">${repeat(5, i => `<path d="${(row+col)%2 ? `M${10+i*18} 0A${10+i*18} ${10+i*18} 0 0 1 0 ${10+i*18}` : `M${90-i*18} 0A${90-i*18} ${90-i*18} 0 0 0 0 ${90-i*18}`}"/>`)}</g>`;
      }));
      break;
    case 8: // Bookmark: graphic ribbon, suspended above fine ruled pages.
      body = `<rect x="145" y="130" width="310" height="530" rx="8"/><path d="M168 130V660M195 180H420M195 205H420"/><path d="M345 130V350L380 320L415 350V130Z" fill="black"/>` + repeat(10, i => `<path d="M195 ${390+i*20}H420"/>`) + `<path d="M155 675H445"/>`;
      break;
    case 9: // Eclipse: a quiet crescent with a constellation of measured points.
      body = `<circle cx="300" cy="355" r="145" fill="white" stroke="none"/><circle cx="355" cy="310" r="137" fill="black" stroke="none"/>` + repeat(9, i => `<circle cx="${100+(i*137)%400}" cy="${120+(i*71)%130}" r="${i%3===0 ? 3 : 1.5}" fill="white" stroke="none"/>`) + `<path d="M180 600H420M240 620H360"/><circle cx="300" cy="660" r="3" fill="white"/>`;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 600 800"><rect width="600" height="800" fill="${paper}"/><g fill="none" stroke="${ink}" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">${body}</g></svg>`;
}
export const designs = Array.from({ length: designCount }, (_, i) => `data:image/svg+xml,${encodeURIComponent(generateSleepDesign(i))}`);
