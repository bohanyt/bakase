import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { GuestAsk } from "./GuestAsk";

it("tamu diberi tahu sebelum bertanya bahwa pertanyaan dan jawabannya disimpan di arsip IT", () => {
  const html = renderToStaticMarkup(<GuestAsk onWantLogin={() => {}} />);
  expect(html).toContain("Tanpa login, Bakase tidak membuka dokumen kantor. Pertanyaan dan jawaban disimpan di arsip IT.");
});
