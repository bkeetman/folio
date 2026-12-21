import type { BatchMetadataUpdatePayload } from "../../types/library";

export type BatchCatalogResult = {
  itemId: string;
  catalog: "saved" | "unchanged" | "failed";
  epubIds: string[];
  error: string | null;
};

export type BatchEpubResult = {
  id: string;
  status: "pending" | "writing" | "applied" | "error" | "missing" | "superseded";
  error?: string | null;
};

export type BatchBookState = {
  itemId: string;
  catalog: BatchCatalogResult["catalog"] | "waiting" | "saving";
  files: BatchEpubResult[];
  error?: string | null;
};

export type ApplyBatchMetadata = (
  payload: BatchMetadataUpdatePayload,
  books: BatchBookState[],
  onProgress: (books: BatchBookState[]) => void,
) => Promise<boolean>;

type BatchServices = {
  save: (id: string) => Promise<BatchCatalogResult>;
  write: (ids: string[]) => Promise<BatchEpubResult[]>;
};

export function needsBatchRetry(book: BatchBookState): boolean {
  return book.catalog === "failed" || book.files.some(({ status }) => status === "error" || status === "pending");
}

export async function runBatchSave(
  previous: BatchBookState[],
  services: BatchServices,
  onProgress: (books: BatchBookState[]) => void,
): Promise<BatchBookState[]> {
  const books = [...previous];
  const publish = (index: number, book: BatchBookState) => {
    books[index] = book;
    onProgress([...books]);
  };

  for (const [index, original] of previous.entries()) {
    let book = original;
    if (book.catalog === "waiting" || book.catalog === "failed") {
      publish(index, { ...book, catalog: "saving", error: null });
      try {
        const saved = await services.save(book.itemId);
        book = {
          itemId: book.itemId,
          catalog: saved.catalog,
          error: saved.error,
          files: saved.epubIds.map((id) => ({ id, status: "pending" })),
        };
      } catch (error) {
        book = { ...book, catalog: "failed", error: String(error) };
      }
      publish(index, book);
    }

    for (const file of book.files) {
      if (file.status !== "error" && file.status !== "pending") continue;
      const update = (result: BatchEpubResult) => {
        book = { ...book, files: book.files.map((current) => current.id === file.id ? result : current) };
        publish(index, book);
      };
      update({ id: file.id, status: "writing" });
      try {
        const [result] = await services.write([file.id]);
        if (!result || result.id !== file.id) throw new Error("Folio did not confirm the EPUB result.");
        update(result);
      } catch (error) {
        update({ id: file.id, status: "error", error: String(error) });
      }
    }
  }
  return books;
}
