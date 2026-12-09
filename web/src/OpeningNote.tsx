/** Catatan saat file asli dibuka, dengan bilah kemajuan. Tanpa `share` (ukuran belum diketahui
 * atau sedang digambar) bilahnya bergerak terus supaya terlihat masih bekerja. */
export function OpeningNote({ text, share }: { text: string; share: number | null }) {
  return (
    <div className="loading opening">
      <div
        className="opening-inner"
        role="progressbar"
        aria-label={text}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={share === null ? undefined : Math.floor(share * 100)}
      >
        <span>{text}</span>
        <span className={`opening-bar${share === null ? " busy" : ""}`} aria-hidden="true">
          <span style={share === null ? undefined : { width: `${Math.max(4, share * 100)}%` }} />
        </span>
      </div>
    </div>
  );
}
