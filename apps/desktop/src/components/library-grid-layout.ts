/** Grid geometry shared by `LibraryGrid` and the headless scroll benchmark. */
export const GRID_MIN_CARD_WIDTH = 170;
export const GRID_GAP = 12;
export const GRID_PADDING_X = 24;
export const GRID_CARD_META_HEIGHT = 126;
export const LIST_ROW_ESTIMATE = 78;
export const LIST_OVERSCAN = 10;
export const GRID_OVERSCAN = 4;

/** Number of card columns that fit in a grid of `gridWidth` pixels. */
export function gridLaneCount(gridWidth: number): number {
  const usableWidth = Math.max(0, gridWidth - GRID_PADDING_X);
  if (usableWidth <= 0) return 1;
  return Math.max(1, Math.floor((usableWidth + GRID_GAP) / (GRID_MIN_CARD_WIDTH + GRID_GAP)));
}

/** Estimated height of one grid row: a 2:3 cover plus the card metadata. */
export function gridRowHeight(gridWidth: number, laneCount: number): number {
  const usableWidth = Math.max(0, gridWidth - GRID_PADDING_X);
  const totalGapWidth = Math.max(0, (laneCount - 1) * GRID_GAP);
  const columnWidth = Math.max(0, (usableWidth - totalGapWidth) / laneCount);
  const coverHeight = columnWidth * 1.5; // aspect-[2/3]
  return Math.max(280, Math.round(coverHeight + GRID_CARD_META_HEIGHT + GRID_GAP));
}
