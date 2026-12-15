import { BrainIcon, CaretRightIcon, CheckCircleIcon, SpinnerGapIcon, StopCircleIcon, WarningCircleIcon } from "@phosphor-icons/react";
import { useId } from "react";
import { Mascot } from "./Mascot";
import type { workingMascotState } from "./mascotState";
import type { Step } from "./messages";

function formatSeconds(ms: number) {
  const s = Math.max(1, Math.round(ms / 1000));
  return s < 60 ? `${s} dtk` : `${Math.floor(s / 60)} mnt ${s % 60} dtk`;
}

const WORKING_LABELS = {
  focus: "Mencari dokumen",
  mikir: "Sedang berpikir",
  bicara: "Menjawab",
};

/** Satu baris di atas jawaban. Selama berjalan: maskot dan langkah yang aktif. Setelah selesai:
 * waktu dan jumlah langkah. Langkah dan Pemikiran dibuka dari baris ini. */
export function WorkLine({ state, stopped = false, errored = false, elapsedMs, durationMs, steps, reasoning, open, onToggle }: {
  /** Status maskot selama jawaban berjalan; `null` kalau sudah berhenti. */
  state: ReturnType<typeof workingMascotState> | null;
  /** User menekan Hentikan. Pilihan user, jadi tampil netral, bukan gagal. */
  stopped?: boolean;
  /** Jawaban berhenti karena galat: galat saat mengalir, atau tersimpan sebagian (`partial`). */
  errored?: boolean;
  /** Selama berjalan: waktu sejauh ini. Setelah dihentikan: waktu sampai dihentikan (0 kalau tidak diketahui). */
  elapsedMs: number;
  /** Hanya untuk jawaban yang selesai utuh. */
  durationMs?: number;
  steps: readonly Step[];
  reasoning: string;
  open: boolean;
  onToggle: () => void;
}) {
  const detailId = useId();
  if (state === "tired") {
    return (
      <div className="work compaction-status" role="status">
        <Mascot className="working-mascot" asset={state} placement="compaction" />
        Merangkum obrolan sejauh ini…
      </div>
    );
  }
  const running = state !== null;
  const halted = stopped && !running;
  const failed = steps.filter((step) => step.done && step.failed).length;
  const hasDetail = steps.length > 0 || reasoning.trim() !== "";
  const finished = !running && !halted && durationMs ? durationMs : 0;
  if (!running && !halted && !finished && !hasDetail) return null;
  // Jawaban yang berhenti karena galat di langkah terakhir menyebut langkah itu. Langkah gagal yang
  // dilewati model (mis. read_xlsx kehabisan jatah lalu tetap menjawab) hanya dihitung.
  const last = steps.at(-1);
  const endedOnFailure = errored && !running && !halted && last?.done && last.failed ? last : undefined;
  // Baris merah sudah menyebut satu langkah gagal; jumlahnya tetap ditulis kalau ada yang lain.
  const failedCount = failed > (endedOnFailure ? 1 : 0) ? `, ${failed} gagal` : "";

  const label = running
    ? steps.findLast((step) => !step.done)?.label ?? WORKING_LABELS[state]
    : halted ? (elapsedMs > 0 ? `Dihentikan setelah ${formatSeconds(elapsedMs)}` : "Dihentikan")
    : endedOnFailure ? endedOnFailure.label
    : finished ? `Selesai dalam ${formatSeconds(finished)}` : "";
  const count = steps.length ? `${steps.length} langkah` : "Pemikiran";
  return (
    <div className="work">
      <div className={endedOnFailure ? "work-line failed" : "work-line"}>
        {running ? (
          <Mascot className="working-mascot" asset={state} />
        ) : failed ? (
          <WarningCircleIcon size={16} className="work-icon failed" />
        ) : finished ? (
          <CheckCircleIcon size={16} className="work-icon done" />
        ) : null}
        <span className="work-label" role="status">{label}</span>
        {running && <span className="work-meta" aria-hidden="true"> · {formatSeconds(elapsedMs)}</span>}
        {hasDetail && (
          <button type="button" className="work-toggle" aria-expanded={open} aria-controls={detailId} onClick={onToggle}>
            {label && <span aria-hidden="true"> · </span>}
            {count}
            {!running && failedCount}
            <CaretRightIcon size={13} className="work-caret" aria-hidden="true" />
          </button>
        )}
      </div>
      {open && hasDetail && (
        <div id={detailId} className="work-detail">
          {steps.length > 0 && (
            <ul className="steps">
              {steps.map((step) => {
                const stepFailed = step.done && step.failed;
                // Langkah yang tertinggal saat jawaban berhenti: tidak berputar lagi, tapi juga bukan gagal.
                const left = !step.done && !running;
                return (
                  <li key={step.id} className={stepFailed ? "failed" : step.done ? "done" : undefined}>
                    {stepFailed ? (
                      <WarningCircleIcon size={16} weight="fill" />
                    ) : step.done ? (
                      <CheckCircleIcon size={16} weight="fill" />
                    ) : left ? (
                      <StopCircleIcon size={16} />
                    ) : (
                      <SpinnerGapIcon size={16} className="spin" />
                    )}
                    <span>{left ? `${step.label.replace(/…$/, "")} ${halted ? "dihentikan" : "terhenti"}` : step.label}</span>
                  </li>
                );
              })}
            </ul>
          )}
          {reasoning.trim() !== "" && (
            <div className="work-reasoning">
              <span className="work-reasoning-title"><BrainIcon size={15} aria-hidden="true" /> Pemikiran</span>
              <div className="reasoning-body">{reasoning}</div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
