import assert from "node:assert/strict";
import { test } from "node:test";
import { newChatKeepsDraft } from "./newChat.ts";

test("Chat baru dari halaman lain kembali ke draf yang belum dikirim", () => {
  assert.equal(newChatKeepsDraft("documents", null), true);
  assert.equal(newChatKeepsDraft("apps", null), true);
});

test("Chat baru membuka chat kosong kalau percakapan sudah dimulai atau chat sedang tampil", () => {
  assert.equal(newChatKeepsDraft("documents", "c1"), false);
  assert.equal(newChatKeepsDraft("chat", null), false);
  assert.equal(newChatKeepsDraft("chat", "c1"), false);
});
