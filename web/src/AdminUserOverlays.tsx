import { useLayoutEffect, useRef, type ReactNode } from "react";

const MARGIN = 8;

function positionPopover(popover: HTMLElement, anchor: HTMLElement, alignRight = false, row?: Element | null) {
  const { left, right, top, bottom } = anchor.getBoundingClientRect();
  const { clientWidth, clientHeight } = document.documentElement;
  const start = alignRight ? right - popover.offsetWidth : left;
  popover.style.left = Math.max(MARGIN, Math.min(start, clientWidth - popover.offsetWidth - MARGIN)) + "px";
  if (row) {
    const below = row.getBoundingClientRect().bottom + 4;
    popover.style.top = below + "px";
    popover.style.maxHeight = Math.max(0, clientHeight - below - MARGIN) + "px";
    return;
  }
  popover.style.top = (bottom + popover.offsetHeight + MARGIN < clientHeight
    ? bottom + 4
    : Math.max(MARGIN, top - popover.offsetHeight - 4)) + "px";
}

export function UserTextTip({ anchor }: { anchor: HTMLElement }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = ref.current!;
    if (!element.matches(":popover-open")) element.showPopover();
    positionPopover(element, anchor);
  }, [anchor]);
  return <div ref={ref} popover="manual" className="user-table-popover user-table-tip" aria-hidden="true">{anchor.textContent}</div>;
}
export function UserPopover({ id, anchor, label, menu, onRoom, onClose, children }: {
  id: string;
  anchor: HTMLButtonElement;
  label: string;
  menu?: boolean;
  /** Ada: popover selalu dibuka di bawah baris tabel dan ikut bergeser saat tabel digulir; fungsi ini
   * diminta menggeser tabel naik sebanyak `lack` piksel kalau ruang di bawah baris kurang. */
  onRoom?: (row: HTMLElement, lack: number) => void;
  onClose: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const popover = ref.current!;
    const row = onRoom ? anchor.closest("tr") : null;
    const position = () => positionPopover(popover, anchor, menu, row);
    if (!popover.matches(":popover-open")) {
      anchor.focus({ preventScroll: true });
      popover.showPopover({ source: anchor });
      if (row) {
        const lack = row.getBoundingClientRect().bottom + 4 + popover.offsetHeight + MARGIN - document.documentElement.clientHeight;
        if (lack > 0) onRoom!(row, lack);
      }
    }
    position();
    popover.querySelector<HTMLElement>("input:enabled, button:enabled")?.focus({ preventScroll: true });
    window.addEventListener("resize", position);
    if (row) document.addEventListener("scroll", position, true);
    return () => {
      window.removeEventListener("resize", position);
      document.removeEventListener("scroll", position, true);
    };
  }, [anchor, menu, onRoom]);

  return (
    <div
      id={id}
      ref={ref}
      popover="auto"
      role={menu ? "group" : "dialog"}
      aria-label={label}
      className={menu ? "user-table-popover user-table-menu" : "user-table-popover"}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.preventDefault();
        event.currentTarget.hidePopover();
        onClose();
        requestAnimationFrame(() => anchor.focus({ preventScroll: true }));
      }}
      onToggle={(event) => {
        if (event.currentTarget.matches(":popover-open")) return;
        onClose();
        if (document.activeElement === document.body) anchor.focus({ preventScroll: true });
      }}
    >
      {children}
    </div>
  );
}
