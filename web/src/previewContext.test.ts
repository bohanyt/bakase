import assert from "node:assert/strict";
import { test } from "node:test";
import type { SourceRef } from "./messages.ts";
import { previewKey, sourceTarget } from "./previewContext.ts";

const doc: SourceRef = { n: 1, chunk_id: "7-0-ab", doc_id: 7, title: "Standar.pdf", source: "Review", kind: "pdf", page: 2 };

test("sitasi File Saya dibuka sebagai file, dokumen sebagai potongan sumber", () => {
  const file: SourceRef = {
    n: 2, chunk_id: "file:f1", doc_id: 0, title: "Rekap Mei.xlsx", source: "", kind: "xlsx", page: null,
    file: { id: "f1", size: 2048 },
  };
  assert.deepEqual(sourceTarget(file), {
    type: "file",
    file: { id: "f1", name: "Rekap Mei.xlsx", kind: "xlsx", size: 2048 },
  });
  assert.equal(previewKey(sourceTarget(file)), "file:f1");
  assert.deepEqual(sourceTarget(doc), { type: "source", source: doc });
});
