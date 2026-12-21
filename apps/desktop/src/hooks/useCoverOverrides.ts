import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CoverCache } from "../features/covers/cover-cache";
import { CoverLoader } from "../features/covers/cover-loader";
import { coverBlobFromPayload } from "../features/covers/cover-payload";
import { invoke, isTauri } from "../platform/native";
import type { LibraryItem } from "../types/library";

type CoverOverrideMap = Record<string, string | null>;

type UseCoverOverridesArgs = {
  isDesktop: boolean;
  libraryItems: LibraryItem[];
};

type CoverServices = {
  cache: CoverCache;
  loader: CoverLoader<Blob | null>;
  /** Items whose stored cover could not be read; not requested again by scrolling. */
  missing: Set<string>;
};

async function loadCoverBlob(itemId: string): Promise<Blob | null> {
  return coverBlobFromPayload(await invoke<unknown>("get_cover_blob", { itemId }));
}

function withoutKey(map: CoverOverrideMap, itemId: string): CoverOverrideMap {
  if (!(itemId in map)) return map;
  const next = { ...map };
  delete next[itemId];
  return next;
}

/**
 * Cover object URLs for the Library. Requests follow the viewport through a
 * CoverLoader (bounded concurrency, cancellation, bounded retry) and results
 * live in a bounded CoverCache that revokes URLs on eviction (issue #22).
 */
export function useCoverOverrides({ isDesktop, libraryItems }: UseCoverOverridesArgs) {
  const [coverOverrides, setCoverOverrides] = useState<CoverOverrideMap>({});
  const servicesRef = useRef<CoverServices | null>(null);

  const libraryItemsById = useMemo(
    () => new Map(libraryItems.map((item) => [item.id, item])),
    [libraryItems]
  );

  useEffect(() => {
    if (!isTauri()) return;
    const missing = new Set<string>();
    const cache = new CoverCache({
      revoke: (url) => URL.revokeObjectURL(url),
      onEvict: (itemId) => setCoverOverrides((prev) => withoutKey(prev, itemId)),
    });
    const loader = new CoverLoader<Blob | null>({
      load: loadCoverBlob,
      isSatisfied: (itemId) => cache.has(itemId) || missing.has(itemId),
      onLoaded: (itemId, blob) => {
        if (!blob) {
          missing.add(itemId);
          return;
        }
        missing.delete(itemId);
        const url = URL.createObjectURL(blob);
        cache.set(itemId, url, blob.size);
        if (!cache.has(itemId)) return;
        setCoverOverrides((prev) => ({ ...prev, [itemId]: url }));
      },
      onFailed: (itemId, error) => {
        console.warn(`Cover for "${itemId}" could not be loaded`, error);
      },
    });
    servicesRef.current = { cache, loader, missing };
    return () => {
      loader.dispose();
      cache.clear();
      servicesRef.current = null;
      setCoverOverrides({});
    };
  }, []);

  const fetchCoverOverride = useCallback(async (itemId: string, force = false) => {
    const services = servicesRef.current;
    if (!services) return;
    if (force) services.missing.delete(itemId);
    await services.loader.request(itemId, { force });
  }, []);

  const clearCoverOverride = useCallback((itemId: string) => {
    const services = servicesRef.current;
    services?.cache.delete(itemId);
    services?.missing.delete(itemId);
    setCoverOverrides((prev) => ({ ...prev, [itemId]: null }));
  }, []);

  const refreshCoverForItem = useCallback(
    async (itemId: string) => {
      clearCoverOverride(itemId);
      await fetchCoverOverride(itemId, true);
    },
    [clearCoverOverride, fetchCoverOverride]
  );

  const handleVisibleItemIdsChange = useCallback(
    (visibleItemIds: string[]) => {
      const services = servicesRef.current;
      if (!services) return;
      const withCovers = visibleItemIds.filter((itemId) => libraryItemsById.get(itemId)?.cover_path);
      services.cache.setProtected(withCovers);
      withCovers.forEach((itemId) => services.cache.get(itemId));
      services.loader.setVisible(withCovers);
    },
    [libraryItemsById]
  );

  useEffect(() => {
    if (!isDesktop) return;
    const activeIds = new Set(libraryItems.map((item) => item.id));
    // Removed books: the cache revokes their URLs and onEvict drops them from state.
    servicesRef.current?.cache.retain(activeIds);
  }, [libraryItems, isDesktop]);

  return {
    coverOverrides,
    fetchCoverOverride,
    clearCoverOverride,
    refreshCoverForItem,
    handleVisibleItemIdsChange,
  };
}
