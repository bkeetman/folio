import { batchMatrix } from "../../features/library/batch-matrix";
import type { BatchMetadataUpdatePayload, BookDisplay, Tag } from "../../types/library";

export function BatchChangeMatrix({ books, payload, tags }: {
  books: BookDisplay[];
  payload: BatchMetadataUpdatePayload;
  tags: Tag[];
}) {
  const rows = batchMatrix(books, payload, tags);
  return (
    <div className="divide-y divide-app-border rounded-md border border-app-border">
      {rows.map(({ label, values }) => {
        const counts = new Map<string, number>();
        for (const { before } of values) counts.set(before, (counts.get(before) ?? 0) + 1);
        const changed = values.filter(({ before, after }) => before !== after).length;
        return (
          <details key={label} className="p-2">
            <summary className="cursor-pointer rounded-sm break-words focus-visible:outline focus-visible:outline-app-accent">
              <strong>{label}</strong>
              <span className="ml-2 text-app-ink-muted">
                {counts.size > 1 ? `Mixed · ${counts.size} values` : values[0]?.before} · {changed} of {values.length} changing
              </span>
            </summary>
            <dl className="mt-2 grid gap-2 sm:grid-cols-2">
              {books.map((book, index) => (
                <div key={book.id} className="min-w-0 break-words rounded border border-app-border bg-app-bg p-2">
                  <dt className="font-semibold">{book.title}</dt>
                  <dd>Before · {values[index].before}</dd>
                  <dd>After · {values[index].after}</dd>
                  <dd className="text-app-ink-muted">
                    {values[index].before === values[index].after ? "Unchanged"
                      : label === "Authors" && book.format.toLowerCase() === "epub" ? "Library and EPUB"
                        : "Library"}
                  </dd>
                </div>
              ))}
            </dl>
          </details>
        );
      })}
    </div>
  );
}
