import { PuzzlePieceIcon, QuestionIcon, SidebarSimpleIcon, SparkleIcon, WhatsappLogoIcon, XIcon } from "@phosphor-icons/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { nextRoll, ROLL_ROUNDS, rollDelay, START } from "./helpRoll";
import type { InfoPembuka } from "./InfoUpdate";
import { currentBrowser, type Browser } from "./installBrowser";
import { SupportLink } from "./SupportLink";
import "./HelpMenu.css";

const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";

/** Ikon tombol Bantuan: isi menunya (WhatsApp IT dan pasang extension) bergulir ke samping tiap
 * 2 detik selama 3 putaran, lalu berganti ke tanda tanya dan diam 1 menit. Saat diarahkan kursor
 * selalu tanda tanya. Diam di tanda tanya kalau sistem meminta animasi dikurangi atau isinya hanya
 * satu. */
function HelpGlyph({ whatsapp, canInstall }: { whatsapp: boolean; canInstall: boolean }) {
  const icons = [
    whatsapp && <WhatsappLogoIcon key="wa" size={21} />,
    canInstall && <PuzzlePieceIcon key="ext" size={21} />,
  ].filter((icon) => icon !== false);
  const [reduced, setReduced] = useState(() => globalThis.matchMedia?.(REDUCED_MOTION).matches ?? false);
  // Pengaturan "kurangi animasi" yang diubah saat Bakase terbuka langsung diikuti.
  useEffect(() => {
    const query = globalThis.matchMedia?.(REDUCED_MOTION);
    if (!query) return;
    const update = () => setReduced(query.matches);
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  const rolling = icons.length > 1 && !reduced;
  const [roll, setRoll] = useState(START);
  useEffect(() => {
    if (!rolling) return;
    const timer = setTimeout(() => setRoll((current) => nextRoll(current, icons.length)), rollDelay(roll));
    return () => clearTimeout(timer);
  }, [roll, rolling, icons.length]);
  if (!rolling) return <QuestionIcon size={21} />;
  // Ikon berulang per putaran, plus ikon pertama di ujung supaya akhir putaran sama dengan awalnya.
  const strip = Array.from({ length: ROLL_ROUNDS }, () => icons).flat().concat(icons[0]);
  return (
    <span className={`help-glyph${roll.resting ? " resting" : ""}`} aria-hidden="true">
      <span className="help-roll">
        <span className="help-strip" style={{ transform: `translateX(${-roll.index * 21}px)` }}>
          {strip.map((icon, i) => <span key={i}>{icon}</span>)}
        </span>
      </span>
      <QuestionIcon className="help-q" size={21} />
    </span>
  );
}

/** Menu Bantuan di kanan atas. Info Update selalu ada untuk membuka lagi popupnya, jadi menu ini
 * selalu tampil untuk user yang masuk. Ikonnya tetap hanya menggulir WhatsApp IT dan pasang
 * extension. */
export function HelpMenu({ whatsapp, canInstall, onInstall, onInfoUpdate }: {
  whatsapp?: string | null;
  canInstall: boolean;
  onInstall: () => void;
  /** Membuka popup Info Update di bawah tombol Bantuan; fokus kembali ke tombol itu saat popup
   * ditutup. */
  onInfoUpdate: (pembuka: InfoPembuka) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  return (
    <>
      <button ref={trigger} type="button" className="icon-btn help-trigger" aria-label="Bantuan" popoverTarget="help-menu">
        <HelpGlyph whatsapp={!!whatsapp} canInstall={canInstall} />
      </button>
      <div
        ref={menu}
        id="help-menu"
        popover="auto"
        className="help-menu"
        role="group"
        aria-label="Bantuan"
        onToggle={(event) => {
          if (event.newState === "open") event.currentTarget.querySelector<HTMLElement>("button, a")?.focus();
        }}
      >
        <button type="button" onClick={() => {
          menu.current?.hidePopover();
          trigger.current?.focus();
          onInfoUpdate({ anchor: trigger.current, tempat: "bawah", returnFocus: trigger.current });
        }}>
          <SparkleIcon size={20} />
          <span>Info Update<small>Yang baru di Bakase, 30 hari terakhir</small></span>
        </button>
        {(canInstall || whatsapp) && <hr />}
        {canInstall && (
          <button type="button" onClick={() => {
            menu.current?.hidePopover();
            trigger.current?.focus();
            onInstall();
          }}>
            <SidebarSimpleIcon size={20} />
            <span>Pasang Bakase<small>Tanya sambil buka halaman lain</small></span>
          </button>
        )}
        {canInstall && whatsapp && <hr />}
        <SupportLink whatsapp={whatsapp} menu />
      </div>
    </>
  );
}

type Guide = { address: string; video: string; steps: ReactNode[]; note?: ReactNode };

/** Detik mulai setiap langkah di video; video kedua browser memakai waktu yang sama. */
const STEP_TIMES = [0, 4.4, 8.6, 11, 15.2];

const DROP_STEP = <>Seret file ZIP dari folder Downloads ke halaman itu.</>;
const GUIDES: Record<Exclude<Browser, "firefox">, Guide> = {
  edge: {
    address: "edge://extensions",
    video: "/brand/pasang/edge.mp4",
    steps: [
      <>Nyalakan <strong>Developer mode</strong> (Mode pengembang) di kiri bawah. Kalau tidak terlihat, klik <strong>☰</strong> dulu.</>,
      DROP_STEP,
      <>Klik ikon puzzle, sematkan Bakase, lalu klik <strong>Bakase</strong> dan masuk dengan akun kantor.</>,
    ],
    note: <p>Kalau Edge menawarkan <strong>Turn off extensions</strong>, pilih <strong>Not now</strong>.</p>,
  },
  chrome: {
    address: "chrome://extensions",
    video: "/brand/pasang/chrome.mp4",
    steps: [
      <>Nyalakan <strong>Developer mode</strong> (Mode developer) di kanan atas.</>,
      DROP_STEP,
      <>Klik ikon Bakase di kanan atas, lalu masuk dengan akun kantor.</>,
    ],
  },
};

const BROWSERS: [Browser, string][] = [["edge", "Edge"], ["chrome", "Chrome"], ["firefox", "Firefox"]];

export function ExtensionDialog({ version, onClose }: { version: string; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [browser, setBrowser] = useState<Browser>(() => currentBrowser(navigator.userAgent));
  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
  }, []);
  return (
    <dialog ref={dialog} className="extension-dialog" aria-labelledby="extension-title" onClose={onClose}>
      <div className="extension-dialog-head">
        <h2 id="extension-title">Pasang Bakase</h2>
        <button type="button" className="icon-btn" aria-label="Tutup" onClick={() => dialog.current?.close()}>
          <XIcon size={18} />
        </button>
      </div>
      <p>Cukup sekali. Setelah itu Bakase bisa dibuka di samping halaman apa pun.</p>
      <div className="search-tabs extension-tabs" role="tablist" aria-label="Browser">
        {BROWSERS.map(([id, label]) => (
          <button key={id} type="button" role="tab" aria-selected={browser === id} onClick={() => setBrowser(id)}>
            {label}
          </button>
        ))}
      </div>
      {browser === "firefox"
        ? <p className="extension-none"><strong>Belum ada untuk Firefox.</strong> Pakai Edge atau Chrome dulu.</p>
        : <InstallGuide key={browser} guide={GUIDES[browser]} version={version} />}
    </dialog>
  );
}

function InstallGuide({ guide, version }: { guide: Guide; version: string }) {
  const video = useRef<HTMLVideoElement>(null);
  const [copyStatus, setCopyStatus] = useState("");
  const [step, setStep] = useState(-1);
  const [playback, setPlayback] = useState<"idle" | "playing" | "ended" | "missing">(
    () => matchMedia("(prefers-reduced-motion: reduce)").matches ? "idle" : "playing",
  );
  const blocked = () => setPlayback((now) => now === "playing" ? "idle" : now);
  useEffect(() => {
    if (!matchMedia("(prefers-reduced-motion: reduce)").matches) video.current?.play().catch(blocked);
  }, []);
  async function copyAddress() {
    try {
      await navigator.clipboard.writeText(guide.address);
      setCopyStatus("Disalin. Tempel di tab baru.");
    } catch {
      setCopyStatus("Salin alamat secara manual.");
    }
  }
  const steps = [
    <>
      Unduh file ZIP-nya. Tidak perlu diekstrak.
      <br />
      <a className="extension-download" href="/api/extension.zip" download>Unduh Bakase {version}</a>
    </>,
    <>
      Salin alamat ini, tempel di tab baru, lalu Enter.
      <br />
      <code>{guide.address}</code>
      <button type="button" className="extension-copy" onClick={() => void copyAddress()}>Salin</button>
      <span className="extension-copy-status" role="status">{copyStatus}</span>
    </>,
    ...guide.steps,
  ];
  const hasVideo = playback !== "missing";
  return (
    <>
      <div className={hasVideo ? "extension-guide" : undefined}>
        <ol>
          {steps.map((content, i) => (
            <li key={i} className={i === step ? "on" : undefined}><div>{content}</div></li>
          ))}
        </ol>
        {hasVideo && (
          <div className="extension-video">
            <video
              ref={video}
              src={guide.video}
              muted
              playsInline
              preload="metadata"
              aria-label="Video cara pasang"
              onError={() => setPlayback("missing")}
              onPlay={() => setPlayback("playing")}
              onEnded={() => {
                setPlayback("ended");
                setStep(-1);
              }}
              onTimeUpdate={(event) => {
                const { currentTime, ended } = event.currentTarget;
                if (!ended) setStep(STEP_TIMES.findLastIndex((start) => start <= currentTime));
              }}
            />
            {playback !== "playing" && (
              <button type="button" onClick={() => void video.current?.play().catch(blocked)}>{playback === "ended" ? "Putar lagi" : "Putar"}</button>
            )}
          </div>
        )}
      </div>
      <div className="extension-dialog-foot">
        {guide.note}
        <p><strong>Untuk memperbarui</strong>, unduh lagi lalu seret ke halaman yang sama.</p>
      </div>
    </>
  );
}

export function ExtensionUpdateNotice({ version, onUpdate }: { version: string; onUpdate: () => void }) {
  const storageKey = `app.extensionUpdate.${version}`;
  const [dismissed, setDismissed] = useState(() => {
    try {
      return localStorage.getItem(storageKey) === "dismissed";
    } catch {
      return false;
    }
  });
  if (dismissed) return null;
  return (
    <div className="extension-update">
      <span role="status">Versi baru extension tersedia.</span>
      <button type="button" className="extension-copy" onClick={onUpdate}>Perbarui</button>
      <button type="button" className="icon-btn" aria-label="Tutup pemberitahuan versi baru" onClick={() => {
        setDismissed(true);
        try {
          localStorage.setItem(storageKey, "dismissed");
        } catch {
          /* penyimpanan browser tidak tersedia */
        }
      }}>
        <XIcon size={16} />
      </button>
    </div>
  );
}
