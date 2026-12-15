import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { FileIcon } from "./FileIcon";
import { kindLabel, listedSources, placeLabel, sourceName, thumbnailSource, type SourceRef } from "./messages";
import { SourcePageImage } from "./PageThumbnail";

type OpenCard = { group: string; chunks: string[]; pinned: boolean };
type CardContext = {
  id: string;
  active: OpenCard | null;
  show: (group: string, sources: SourceRef[], button: HTMLButtonElement, pinned: boolean, keyboard?: boolean) => void;
  close: () => void;
  connect: (group: string, button: HTMLButtonElement) => void;
  cancelClose: () => void;
  scheduleClose: () => void;
};

const SourceCardContext = createContext<CardContext | null>(null);

function positionCard(card: HTMLElement, button: HTMLElement) {
  const margin = 10;
  const gap = 5;
  const { left, top, bottom } = button.getBoundingClientRect();
  const { clientWidth, clientHeight } = document.documentElement;
  const above = top - margin - gap;
  const below = clientHeight - bottom - margin - gap;
  const putAbove = above > below;
  card.style.maxHeight = `${Math.max(0, putAbove ? above : below)}px`;
  card.style.left = `${Math.max(margin, Math.min(left, clientWidth - card.offsetWidth - margin))}px`;
  card.style.top = `${putAbove ? top - card.offsetHeight - gap : bottom + gap}px`;
}

/** Kartu ikut pindah saat halaman digulir, jendela diubah, atau isinya menyusut (gambar halaman gagal). */
function followAnchor(card: HTMLElement | null, anchor: () => HTMLElement | null) {
  const reposition = () => {
    const button = anchor();
    if (card && button) positionCard(card, button);
  };
  const resize = new ResizeObserver(reposition);
  if (card) resize.observe(card);
  document.addEventListener("scroll", reposition, true);
  window.addEventListener("resize", reposition);
  return () => {
    resize.disconnect();
    document.removeEventListener("scroll", reposition, true);
    window.removeEventListener("resize", reposition);
  };
}

/** Baris kartu sumber. Halaman PDF pertama ikut tampil sebagai gambar. */
function SourceRows({ sources, onOpen }: { sources: readonly SourceRef[]; onOpen: (source: SourceRef) => void }) {
  const thumbnail = thumbnailSource(sources);
  return sources.map((source) => {
    const place = (source.file && "File Saya") || source.image?.place || (source.sheet && `Sheet ${source.sheet}`) || placeLabel(source.kind, source.page);
    return (
      <button key={source.chunk_id} type="button" className="source-pop-row" onClick={() => onOpen(source)}>
        {source === thumbnail && <SourcePageImage source={source} />}
        <span aria-hidden="true"><FileIcon kind={source.kind} size={17} /></span>
        <span>
          <strong>{sourceName(source)}</strong>
          <small>{place || kindLabel(source.kind)}{source.scan ? " · scan" : ""}</small>
        </span>
      </button>
    );
  });
}

export function SourceCards({ sources, onOpen, children }: {
  sources: readonly SourceRef[];
  onOpen: (source: SourceRef) => void;
  children: ReactNode;
}) {
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const pop = useRef<HTMLSpanElement>(null);
  const anchor = useRef<HTMLButtonElement>(null);
  const closeTimer = useRef<number>(undefined);
  const focus = useRef<"trigger" | "first" | null>(null);
  const [active, setActive] = useState<OpenCard | null>(null);
  const selected = active?.chunks.flatMap((chunk) => sources.find((source) => source.chunk_id === chunk) ?? []) ?? [];

  function cancelClose() {
    window.clearTimeout(closeTimer.current);
  }

  function close() {
    cancelClose();
    pop.current?.hidePopover();
    setActive(null);
    focus.current = null;
  }

  function show(group: string, refs: SourceRef[], button: HTMLButtonElement, pinned: boolean, keyboard = false) {
    if (!pinned && document.querySelector(".source-pop[data-pinned]:popover-open")) return;
    cancelClose();
    focus.current = keyboard ? "first" : document.activeElement === button ? "trigger" : null;
    setActive({ group, chunks: refs.map((source) => source.chunk_id), pinned });
  }

  function scheduleClose() {
    cancelClose();
    if (active?.pinned) return;
    closeTimer.current = window.setTimeout(() => {
      if (!pop.current?.matches(":hover, :focus-within")) close();
    }, 220);
  }

  function connect(group: string, button: HTMLButtonElement) {
    const card = pop.current;
    if (!card || active?.group !== group || !card.matches(":popover-open")) return;
    positionCard(card, button);
    const restoreFocus = focus.current === "trigger" && button !== anchor.current && document.activeElement === document.body;
    anchor.current = button;
    if (restoreFocus) button.focus();
  }

  // Markdown bisa mengganti tombol saat daftar rapat berubah menjadi daftar longgar.
  useLayoutEffect(() => {
    const card = pop.current;
    if (!card || !active) return;
    const button = root.current?.querySelector<HTMLButtonElement>(`[data-source-group="${CSS.escape(active.group)}"]`);
    if (!button || !selected.length) {
      close();
      return;
    }
    if (!card.matches(":popover-open")) card.showPopover({ source: button });
    connect(active.group, button);
    if (focus.current === "first") {
      focus.current = null;
      card.querySelector("button")?.focus();
    }
  });

  const open = !!active;
  useEffect(() => {
    if (!open) return;
    const stop = followAnchor(pop.current, () => anchor.current?.isConnected ? anchor.current : null);
    return () => {
      stop();
      cancelClose();
    };
  }, [open]);

  return (
    <SourceCardContext.Provider value={{ id, active, show, close, connect, cancelClose, scheduleClose }}>
      <div className="md" data-quote-source="Jawaban Bakase" ref={root} onKeyDown={(event) => {
        if (event.key !== "Escape" || !active || !pop.current?.matches(":popover-open")) return;
        event.preventDefault();
        close();
        anchor.current?.focus();
      }} onFocus={() => {
        if (!active) return;
        focus.current = document.activeElement === anchor.current ? "trigger" : null;
      }} onBlur={(event) => {
        const next = event.relatedTarget;
        if (active && next && next !== document.body && next !== anchor.current && !pop.current?.contains(next)) close();
      }}>
        {children}
        <span ref={pop} id={id} className="source-pop" popover="auto" data-pinned={active?.pinned || undefined}
          role="group" aria-label="Sumber bagian ini"
          onToggle={(event) => {
            if (!event.currentTarget.matches(":popover-open")) setActive(null);
          }}
          onPointerEnter={cancelClose} onPointerLeave={scheduleClose}>
          <span className="source-pop-title" aria-hidden="true">Sumber bagian ini</span>
          <SourceRows sources={selected} onOpen={(source) => {
            close();
            anchor.current?.focus();
            onOpen(source);
          }} />
        </span>
      </div>
    </SourceCardContext.Provider>
  );
}

export function SourceChip({ group, sources }: { group: string; sources: SourceRef[] }) {
  const card = useContext(SourceCardContext);
  if (!card) return null;
  const first = sources[0];
  const more = sources.length - 1;
  const expanded = card.active?.group === group;
  return (
    <button type="button" className="source-chip" data-source-group={group}
      ref={(button) => { if (button) card.connect(group, button); }}
      aria-label={`Sumber bagian ini, ${sourceName(first)}${more ? ` dan ${more} sumber lain` : ""}`}
      aria-controls={card.id} aria-expanded={expanded}
      onPointerEnter={(event) => {
        card.cancelClose();
        if (event.pointerType === "mouse" && !event.buttons && !expanded && !card.active?.pinned) {
          card.show(group, sources, event.currentTarget, false);
        }
      }}
      onPointerLeave={() => { if (expanded) card.scheduleClose(); }}
      onClick={(event) => {
        if (expanded && card.active?.pinned) card.close();
        else card.show(group, sources, event.currentTarget, true, event.detail === 0);
      }}>
      <span className="source-chip-icon" aria-hidden="true"><FileIcon kind={first.kind} size={13} /></span>
      <span className="source-title">{sourceName(first)}</span>
      {more > 0 && <strong className="source-more">+{more}</strong>}
    </button>
  );
}

/** Tombol "N sumber" di bawah jawaban: semua dokumen yang dikutip, dalam kartu yang sama. */
export function SourceList({ sources, onOpen }: { sources: readonly SourceRef[]; onOpen: (source: SourceRef) => void }) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const listed = listedSources(sources);

  useEffect(() => {
    if (!open) return;
    return followAnchor(pop.current, () => button.current);
  }, [open]);

  if (!listed.length) return null;
  const kinds = [...new Set(listed.map((source) => source.kind))].slice(0, 3);
  return (
    <>
      <button ref={button} type="button" className="sources-btn" popoverTarget={id} aria-expanded={open} aria-controls={id}>
        <span className="sources-btn-icons" aria-hidden="true">
          {kinds.map((kind) => <span key={kind} className="source-chip-icon"><FileIcon kind={kind} size={13} /></span>)}
        </span>
        {listed.length} sumber
      </button>
      <div ref={pop} id={id} className="source-pop" popover="auto" role="group" aria-label="Sumber jawaban ini"
        onBeforeToggle={(event) => {
          // Ukuran kartu baru diketahui setelah terbuka; sampai diletakkan, kartu disembunyikan.
          if (event.newState === "open") event.currentTarget.style.visibility = "hidden";
        }}
        onToggle={(event) => {
          const card = event.currentTarget;
          setOpen(event.newState === "open");
          if (event.newState !== "open" || !button.current) return;
          positionCard(card, button.current);
          card.style.visibility = "";
        }}>
        <span className="source-pop-title" aria-hidden="true">Sumber jawaban ini</span>
        <SourceRows sources={listed} onOpen={(source) => {
          pop.current?.hidePopover();
          button.current?.focus();
          onOpen(source);
        }} />
      </div>
    </>
  );
}
