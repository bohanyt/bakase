import { ArrowLeftIcon, ListIcon } from "@phosphor-icons/react";
import type { ReactNode, Ref } from "react";
import type { PageHead } from "./pageHead";

/** Kepala kolom utama. Mode gelap ada di menu akun. "Kembali ke chat" tampil di layar sempit
 * dan saat sidebar desktop diciutkan; selama sidebar terbuka daftar chatnya sudah terlihat. Di panel
 * extension kepalanya 44 px: menu atau panah kembali, judul halaman, lalu Bantuan. */
export function MainHead({ panel, title, head, menuRef, onMenu, onChat, backWide = false, help }: {
  panel: boolean;
  /** Judul di kepala panel: judul percakapan atau halaman yang dibuka dari halaman lain. */
  title?: string;
  head: PageHead | null;
  menuRef?: Ref<HTMLButtonElement>;
  onMenu: () => void;
  /** Ada kalau halaman yang terbuka bukan chat. */
  onChat?: () => void;
  /** Sidebar desktop diciutkan: "Kembali ke chat" juga tampil di layar lebar. */
  backWide?: boolean;
  help: ReactNode;
}) {
  const menu = (
    <button ref={menuRef} type="button" className="icon-btn mobile-only" aria-label="Buka menu" onClick={onMenu}>
      <ListIcon size={20} />
    </button>
  );
  if (panel) {
    return (
      <header className={"main-head panel-head" + (title ? " has-title" : "")}>
        {head ? (
          <button type="button" className="icon-btn" aria-label={head.backLabel} title={head.backLabel} onClick={head.back}>
            <ArrowLeftIcon size={20} />
          </button>
        ) : menu}
        <span className="head-title">{title}</span>
        {help}
      </header>
    );
  }
  return (
    <header className="main-head">
      {menu}
      {onChat && (
        <button type="button" className={"text-btn back" + (backWide ? " back-wide" : "")} onClick={onChat}>
          <ArrowLeftIcon size={16} /> Kembali ke chat
        </button>
      )}
      <span className="head-spacer" />
      {help}
    </header>
  );
}
