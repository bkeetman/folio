export function captureBatchSelection(selection: ReadonlySet<string>): Set<string> {
  return new Set(selection);
}

export function countResultsOutsideBatch(
  selection: ReadonlySet<string>,
  results: ReadonlyArray<{ id: string }>,
): number {
  return results.filter(({ id }) => !selection.has(id)).length;
}
