import { useId, useLayoutEffect, useRef } from "react";

export type Confirmation = {
  /** Tombol yang membuka dialog; fokus kembali ke sini saat dialog ditutup. */
  anchor: HTMLElement;
  title: string;
  description: string;
  label: string;
  /** Aksi merusak (Hapus, Nonaktifkan): tombolnya merah. */
  danger?: boolean;
  run: () => void;
};

/** Dialog konfirmasi milik aplikasi, pengganti `window.confirm`. Dipakai Admin, Laporan IT,
 * hapus chat, dan hapus file. */
export function ConfirmDialog({ confirmation, onClose }: { confirmation: Confirmation; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const judul = useId();
  const isi = useId();
  useLayoutEffect(() => {
    const element = dialog.current!;
    if (!element.open) {
      confirmation.anchor.focus({ preventScroll: true });
      element.showModal();
    }
  }, [confirmation.anchor]);

  return (
    <dialog
      ref={dialog}
      className="confirm-dialog"
      role="alertdialog"
      aria-labelledby={judul}
      aria-describedby={isi}
      onKeyDown={(event) => {
        // Esc hanya menutup dialog ini, tidak ikut menutup laci menu di HP.
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.preventDefault();
        event.currentTarget.close();
      }}
      onClose={(event) => {
        const accepted = event.currentTarget.returnValue === "ok";
        onClose();
        confirmation.anchor.focus({ preventScroll: true });
        if (accepted) confirmation.run();
      }}
    >
      <form method="dialog">
        <h2 id={judul} className="confirm-title">{confirmation.title}</h2>
        <p id={isi} className="confirm-text">{confirmation.description}</p>
        <div className="confirm-actions">
          <button value="cancel" autoFocus>Batal</button>
          <button className={confirmation.danger ? "confirm-ok danger" : "confirm-ok"} value="ok">{confirmation.label}</button>
        </div>
      </form>
    </dialog>
  );
}
