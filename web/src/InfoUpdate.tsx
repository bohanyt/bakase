import { FilesIcon, FoldersIcon, NotePencilIcon, SparkleIcon, SquaresFourIcon, UsersIcon, XIcon } from "@phosphor-icons/react";
import { useId, useLayoutEffect, useRef, useState, type Ref } from "react";
import { GAGAL, KOSONG, fokusPerluKembali, kelompokkan, letakInfo, subjudul, tanggalPendek, type InfoGrup, type InfoTempat, type InfoUpdate } from "./infoUpdateState";

/** Ikon kelompok sama dengan ikon menunya di sidebar dan menu akun. */
const IKON: Record<InfoGrup, typeof FoldersIcon> = {
  aplikasi: SquaresFourIcon,
  sumber: FoldersIcon,
  chat: NotePencilIcon,
  "file-saya": FilesIcon,
  admin: UsersIcon,
};

/** Yang membuka popup: patokan letaknya di desktop, dan elemen yang menerima fokus lagi
 * setelah popup ditutup. Baris sidebar hilang setelah dibuka, jadi fokusnya kembali ke tombol
 * user. */
export type InfoPembuka = { anchor: HTMLElement | null; tempat: InfoTempat; returnFocus: HTMLElement | null };

/** Patokan popup di desktop. Tanpa patokan (HP, panel extension) popup jadi dialog modal. */
export type InfoAnker = { el: HTMLElement; tempat: InfoTempat };

/** Id popup di desktop, untuk `aria-controls` baris sidebar. */
export const INFO_POP_ID = "info-update-pop";

/** Menutup popup desktop kalau masih terbuka, seperti tombol X. */
function tutupPopInfo() {
  const pop = document.getElementById(INFO_POP_ID);
  if (pop?.matches(":popover-open")) pop.hidePopover();
}

/** Baris di kaki sidebar, di atas nama user. Hanya dipasang kalau ada yang baru. Selama popup
 * di desktop terbuka (juga yang dibuka dari menu Bantuan), klik baris ini menutup popup seperti
 * tombol X, bukan membukanya lagi. Klik mouse biasanya sudah menutupnya lebih dulu sebagai klik di
 * luar popup; Enter dari keyboard belum. Membuka lagi akan menandai semuanya dilihat, barisnya
 * hilang, dan popup tertinggal mengambang di tempat baris tadi. */
export function InfoUpdateRow({ baru, collapsed, terbuka = false, onOpen }: {
  baru: number;
  collapsed: boolean;
  terbuka?: boolean;
  onOpen: (row: HTMLElement) => void;
}) {
  return (
    <button
      type="button"
      className="side-row info-row"
      aria-expanded={terbuka}
      aria-controls={terbuka ? INFO_POP_ID : undefined}
      onClick={(event) => {
        if (terbuka) tutupPopInfo();
        else onOpen(event.currentTarget);
      }}
      title="Info Update"
      aria-label={`Info Update, ${baru} baru`}
    >
      {collapsed ? (
        <span className="info-icon" aria-hidden="true">
          <SparkleIcon size={18} />
          <span className="info-dot" />
        </span>
      ) : (
        <>
          <span className="info-dot" aria-hidden="true" />
          <span>Info Update</span>
          <span className="info-count" aria-hidden="true">{baru} baru</span>
        </>
      )}
    </button>
  );
}

type Isi = { info: InfoUpdate | null; baru: number; gagal: boolean };

/** Popup Info Update. Di desktop menempel ke pembukanya tanpa menggelapkan halaman; di HP
 * dialog modal selebar layar. `info` null selama daftar pertama belum datang. `onClose` menerima
 * apakah fokus perlu dikembalikan: tidak, kalau popup tertutup karena user mengklik elemen lain. */
export function InfoUpdateDialog({ info, baru, gagal = false, anker = null, onClose }: Omit<Isi, "gagal"> & {
  gagal?: boolean;
  anker?: InfoAnker | null;
  onClose: (fokusKembali: boolean) => void;
}) {
  const isi = { info, baru, gagal };
  return anker ? <InfoPopover isi={isi} anker={anker} onClose={onClose} /> : <InfoModal isi={isi} onClose={onClose} />;
}

function InfoModal({ isi, onClose }: { isi: Isi; onClose: (fokusKembali: boolean) => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const judul = useId();
  const keterangan = useId();
  useLayoutEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
  }, []);
  return (
    <dialog
      ref={dialog}
      className="info-dialog"
      aria-labelledby={judul}
      aria-describedby={keterangan}
      onKeyDown={(event) => {
        // Esc hanya menutup popup ini, tidak ikut menutup laci menu di HP.
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.preventDefault();
        event.currentTarget.close();
      }}
      // Isi popup punya pembungkus sendiri, jadi klik yang mengenai <dialog> berarti klik di luar.
      onClick={(event) => {
        if (event.target === event.currentTarget) event.currentTarget.close();
      }}
      onClose={() => onClose(true)}
    >
      <InfoIsi {...isi} judul={judul} keterangan={keterangan} onTutup={() => dialog.current?.close()} />
    </dialog>
  );
}

function InfoPopover({ isi, anker, onClose }: { isi: Isi; anker: InfoAnker; onClose: (fokusKembali: boolean) => void }) {
  const pop = useRef<HTMLDivElement>(null);
  const tutup = useRef<HTMLButtonElement>(null);
  // Dicatat sebelum popup disembunyikan: browser bisa memindahkan fokus saat menyembunyikannya.
  const fokusDiDalam = useRef(true);
  const judul = useId();
  const keterangan = useId();
  useLayoutEffect(() => {
    const el = pop.current;
    if (!el) return;
    const letakkan = () => {
      if (!anker.el.isConnected) return;
      const { clientWidth, clientHeight } = document.documentElement;
      const letak = letakInfo(anker.tempat, anker.el.getBoundingClientRect(), { width: clientWidth, height: clientHeight });
      const px = (n: number | undefined) => (n === undefined ? "" : `${n}px`);
      Object.assign(el.style, {
        left: px(letak.left),
        right: px(letak.right),
        top: px(letak.top),
        bottom: px(letak.bottom),
        width: px(letak.width),
        maxHeight: px(letak.maxHeight),
      });
    };
    letakkan();
    if (!el.matches(":popover-open")) el.showPopover();
    tutup.current?.focus({ preventScroll: true });
    window.addEventListener("resize", letakkan);
    return () => window.removeEventListener("resize", letakkan);
  }, [anker]);
  return (
    <div
      ref={pop}
      id={INFO_POP_ID}
      popover="auto"
      role="dialog"
      className="info-pop"
      aria-labelledby={judul}
      aria-describedby={keterangan}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.preventDefault();
        event.currentTarget.hidePopover();
      }}
      onBeforeToggle={(event) => {
        if (event.newState !== "closed") return;
        fokusDiDalam.current = fokusPerluKembali(document.activeElement, event.currentTarget);
      }}
      // Esc, klik di luar, dan tombol tutup semuanya lewat sini.
      onToggle={(event) => {
        if (event.newState === "closed") onClose(fokusDiDalam.current);
      }}
    >
      <InfoIsi {...isi} judul={judul} keterangan={keterangan} tutupRef={tutup} onTutup={() => pop.current?.hidePopover()} />
    </div>
  );
}

function InfoIsi({ info, baru, gagal, judul, keterangan, tutupRef, onTutup }: Isi & {
  judul: string;
  keterangan: string;
  tutupRef?: Ref<HTMLButtonElement>;
  onTutup: () => void;
}) {
  const kelompok = kelompokkan(info?.entri ?? []);
  // Garis di bawah judul hanya saat daftar sudah digulir, supaya isi tidak tampak menumpuk di
  // bawah subjudul.
  const [digulir, setDigulir] = useState(false);
  return (
    <>
      <div className={digulir ? "info-head digulir" : "info-head"}>
        <div>
          <h2 id={judul}>Info Update</h2>
          <p id={keterangan} className="info-sub">{subjudul(baru)}</p>
        </div>
        <button ref={tutupRef} type="button" className="info-close" aria-label="Tutup" onClick={onTutup}>
          <XIcon size={14} />
        </button>
      </div>
      <div className="info-list" onScroll={(event) => setDigulir(event.currentTarget.scrollTop > 0)}>
        {info === null ? (
          <p className="info-empty" role={gagal ? "alert" : undefined}>{gagal ? GAGAL : "Memuat…"}</p>
        ) : kelompok.length === 0 ? (
          <p className="info-empty">{KOSONG}</p>
        ) : (
          kelompok.map(({ id, label, entri }) => {
            const Icon = IKON[id];
            return (
              <section key={id} className="info-group" aria-label={label}>
                <h3 className="info-grup">
                  <Icon size={15} aria-hidden="true" />
                  {label}
                </h3>
                <ul>
                  {entri.map((e) => (
                    <li key={e.id}>
                      <div className="info-line">
                        <span>
                          <b>{e.judul}.</b> {e.teks}
                        </span>
                        <span className="info-date">{tanggalPendek(e.tanggal)}</span>
                      </div>
                      {e.contoh.length > 0 && <div className="info-contoh">{e.contoh.join(" · ")}</div>}
                    </li>
                  ))}
                </ul>
              </section>
            );
          })
        )}
      </div>
    </>
  );
}
