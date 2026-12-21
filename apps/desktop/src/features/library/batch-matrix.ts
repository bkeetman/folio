import { LANGUAGE_OPTIONS } from "../../lib/languageFlags";
import type { BatchMetadataUpdatePayload, BookDisplay, Tag } from "../../types/library";

type Value = string | number | readonly string[] | null | undefined;
type Field = {
  label: string;
  before: (book: BookDisplay) => Value;
  after: (book: BookDisplay) => Value;
};

const languageName = (code: string | null | undefined) =>
  LANGUAGE_OPTIONS.find((option) => option.code === code)?.name ?? code;

function display(value: Value): string {
  return (Array.isArray(value) ? value.join(", ") : String(value ?? "")) || "Empty";
}

export function batchMatrix(books: BookDisplay[], payload: BatchMetadataUpdatePayload, tags: Tag[]) {
  const fields: Field[] = [];
  if (payload.genres) {
    fields.push({ label: "Categories", before: (book) => book.genres, after: () => payload.genres });
  }
  if (payload.authors) {
    const requested = payload.authors.map((name) => name.trim().replace(/\s+/g, " "));
    fields.push({
      label: "Authors", before: (book) => book.authors,
      after: (book) => {
        const authors = payload.authorMode === "append" ? [...book.authors] : [];
        for (const name of requested) {
          if (!authors.some((author) => author.toLowerCase() === name.toLowerCase())) authors.push(name);
        }
        return authors;
      },
    });
  }
  if (payload.clearLanguage || payload.language) {
    fields.push({
      label: "Language", before: (book) => languageName(book.language),
      after: () => payload.clearLanguage ? null : languageName(payload.language),
    });
  }
  if (payload.clearSeries || payload.series) {
    fields.push({
      label: "Series", before: (book) => book.series,
      after: () => payload.clearSeries ? null : payload.series?.trim().replace(/\s+/g, " "),
    });
  }
  if (payload.clearSeries || payload.clearSeriesIndex || payload.seriesIndex !== undefined) {
    fields.push({
      label: "Series position", before: (book) => book.seriesIndex,
      after: () => payload.clearSeries || payload.clearSeriesIndex ? null : payload.seriesIndex,
    });
  }
  if (payload.clearPublishedYear || payload.publishedYear !== undefined) {
    fields.push({
      label: "Publication year", before: (book) => book.year === "—" ? null : book.year,
      after: () => payload.clearPublishedYear ? null : payload.publishedYear,
    });
  }
  if (payload.clearTags || payload.tagIds) {
    const requested = payload.tagIds ?? [];
    const names = (ids: string[]) => ids.map((id) => tags.find((tag) => tag.id === id)?.name ?? id).sort();
    const before = (book: BookDisplay) => (book.tags ?? []).map(({ id }) => id);
    fields.push({
      label: "Tags", before: (book) => names(before(book)),
      after: (book) => {
        if (payload.clearTags) return [];
        if (payload.tagMode === "replace") return names(requested);
        if (payload.tagMode === "remove") return names(before(book).filter((id) => !requested.includes(id)));
        return names([...new Set([...before(book), ...requested])]);
      },
    });
  }
  return fields.map(({ label, before, after }) => ({
    label,
    values: books.map((book) => ({ before: display(before(book)), after: display(after(book)) })),
  }));
}
