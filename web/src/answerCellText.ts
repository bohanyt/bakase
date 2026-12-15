import { isValidElement, type ReactNode } from "react";

/** Isi sel sependek ini (angka, tanggal, nama singkat) tidak dipatahkan ke baris kedua; teks panjang tetap membungkus. */
export const SHORT_CELL = 12;

/** Panjang teks yang terlihat di sel, termasuk teks di dalam tebal, miring, atau tautan. */
export function cellTextLength(node: ReactNode): number {
  if (typeof node === "string") return node.length;
  if (typeof node === "number") return String(node).length;
  if (Array.isArray(node)) return node.reduce((total: number, child: ReactNode) => total + cellTextLength(child), 0);
  // Gambar di jawaban tampil sebagai "[Gambar: alt]", jadi alt ikut dihitung.
  if (isValidElement<{ children?: ReactNode; alt?: unknown }>(node)) {
    const alt = typeof node.props.alt === "string" ? node.props.alt.length + 10 : 0;
    return alt + cellTextLength(node.props.children);
  }
  return 0;
}
