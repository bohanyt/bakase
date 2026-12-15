import { DotsThreeIcon, FilesIcon, FoldersIcon, KeyIcon, MagnifyingGlassIcon, NotePencilIcon, PencilSimpleIcon, SidebarSimpleIcon, SignOutIcon, SquaresFourIcon, TrashIcon, UsersIcon } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { departmentList, ARCHIVE_ACCESS, type User } from "./api";
import { ConfirmDialog, type Confirmation } from "./ConfirmDialog";
import { InfoUpdateRow, type InfoPembuka } from "./InfoUpdate";
import { ThemeMenuItem } from "./ThemeToggle";
import { groupLabel } from "./time";

export type Conversation = { id: string; title: string; updated_at: number };

/** Halaman yang dibuka dari baris atas sidebar. */
export type SidePage = "documents" | "files" | "apps";

const PAGES: Array<{ id: SidePage; label: string; Icon: typeof FoldersIcon }> = [
  { id: "documents", label: "Sumber Data", Icon: FoldersIcon },
  { id: "files", label: "File Saya", Icon: FilesIcon },
  { id: "apps", label: "Aplikasi", Icon: SquaresFourIcon },
];

const GROUP_ORDER = ["Hari ini", "Kemarin", "7 hari terakhir", "30 hari terakhir", "Lebih lama"];

function initials(name: string) {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]!.toUpperCase())
    .join("");
}

function ConversationItem({
  c,
  active,
  onSelect,
  onRename,
  onDelete,
}: {
  c: Conversation;
  active: boolean;
  onSelect: () => void;
  onRename: (title: string) => void;
  /** Selesai saat penghapusan selesai, berhasil atau gagal. */
  onDelete: () => Promise<void>;
}) {
  const [menu, setMenu] = useState(false);
  const [editing, setEditing] = useState(false);
  const [title, setTitle] = useState(c.title);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  // Selama penghapusan berjalan, Hapus tidak bisa dipilih lagi supaya tidak terkirim dua kali.
  const [deleting, setDeleting] = useState(false);
  const itemRef = useRef<HTMLDivElement>(null);
  const moreRef = useRef<HTMLButtonElement>(null);

  // Menu opsi juga tertutup dengan Esc atau klik/sentuh di luar, bukan hanya saat mouse keluar.
  useEffect(() => {
    if (!menu) return;
    const close = (e: MouseEvent) => {
      if (!itemRef.current?.contains(e.target as Node)) setMenu(false);
    };
    // Fase capture supaya Esc ini dipakai menu dulu dan tidak ikut menutup drawer.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setMenu(false);
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [menu]);

  if (editing) {
    return (
      <form
        className="conv-item editing"
        onSubmit={(e) => {
          e.preventDefault();
          setEditing(false);
          if (title.trim() && title.trim() !== c.title) onRename(title.trim());
        }}
      >
        <input
          id={`rename-${c.id}`}
          value={title}
          autoFocus
          onChange={(e) => setTitle(e.target.value)}
          onBlur={() => {
            setEditing(false);
            setTitle(c.title);
          }}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            // Esc hanya membatalkan ganti nama, tidak ikut menutup drawer.
            e.preventDefault();
            setEditing(false);
            setTitle(c.title);
          }}
          aria-label="Judul percakapan"
        />
      </form>
    );
  }

  return (
    <>
      <div ref={itemRef} className={`conv-item${active ? " active" : ""}${confirmation ? " confirming" : ""}`}>
        <button type="button" className="conv-title" onClick={onSelect} title={c.title}>
          {c.title}
        </button>
        <button ref={moreRef} type="button" className="conv-more" aria-label="Opsi percakapan" onClick={() => setMenu((m) => !m)}>
          <DotsThreeIcon size={16} />
        </button>
        {menu && (
          <div className="menu conv-menu" onMouseLeave={() => setMenu(false)}>
            <button
              type="button"
              onClick={() => {
                setMenu(false);
                setTitle(c.title);
                setEditing(true);
              }}
            >
              <PencilSimpleIcon size={15} /> Ganti nama
            </button>
            <button
              type="button"
              className="danger"
              disabled={deleting}
              onClick={() => {
                setMenu(false);
                setConfirmation({
                  anchor: moreRef.current!,
                  title: "Hapus percakapan?",
                  description: `"${c.title}" dihapus dari daftar. Salinannya tetap disimpan di arsip IT.`,
                  label: "Hapus",
                  danger: true,
                  run: () => {
                    setDeleting(true);
                    void onDelete().finally(() => setDeleting(false));
                  },
                });
              }}
            >
              <TrashIcon size={15} /> Hapus
            </button>
          </div>
        )}
      </div>
      {confirmation && <ConfirmDialog confirmation={confirmation} onClose={() => setConfirmation(null)} />}
    </>
  );
}

/** Menu akun di kaki sidebar. Mode gelap ada di sini, bukan di kepala halaman. */
export function UserMenu({ user, onAdmin, onPassword, onLogout }: {
  user: User;
  onAdmin: () => void;
  onPassword: () => void;
  onLogout: () => void;
}) {
  return (
    <div className="menu user-menu">
      <div className="menu-email">
        {user.email}
        {user.big_five && <span className="menu-akses">Akses dari ARCHIVE: {ARCHIVE_ACCESS}</span>}
      </div>
      {user.role === "admin" && (
        <button type="button" onClick={onAdmin}>
          <UsersIcon size={15} /> Admin
        </button>
      )}
      <button type="button" onClick={onPassword}>
        <KeyIcon size={15} /> Ganti password
      </button>
      <ThemeMenuItem />
      <button type="button" onClick={onLogout}>
        <SignOutIcon size={15} /> Keluar
      </button>
    </div>
  );
}

export function Sidebar({
  user,
  conversations,
  activeId,
  collapsed,
  width,
  onToggle,
  onNewChat,
  onSearch,
  onSelect,
  onRename,
  onDelete,
  page,
  onPage,
  showApps,
  infoUpdate = null,
  infoTerbuka = false,
  onInfoUpdate,
  onAdmin,
  onPassword,
  onLogout,
}: {
  user: User;
  conversations: Conversation[];
  activeId: string | null;
  collapsed: boolean;
  width: number;
  onToggle: () => void;
  onNewChat: () => void;
  onSearch: () => void;
  onSelect: (id: string) => void;
  onRename: (id: string, title: string) => void;
  onDelete: (id: string) => Promise<void>;
  page: SidePage | null;
  onPage: (page: SidePage) => void;
  /** Ada aplikasi yang boleh dipakai user ini. */
  showApps: boolean;
  /** Jumlah Info Update yang baru; null kalau tidak ada, dan baris di kaki sidebar tidak tampil. */
  infoUpdate?: number | null;
  /** Popup Info Update sedang terbuka di desktop; klik barisnya menutup popup seperti tombol X. */
  infoTerbuka?: boolean;
  /** Membuka popup Info Update di atas barisnya (di samping ikon kalau sidebar ciut). Fokus
   * kembali ke tombol user saat popup ditutup, karena barisnya hilang setelah dibuka. */
  onInfoUpdate?: (pembuka: InfoPembuka) => void;
  onAdmin: () => void;
  onPassword: () => void;
  onLogout: () => void;
}) {
  const [userMenu, setUserMenu] = useState(false);
  const userRef = useRef<HTMLDivElement>(null);
  const userButton = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!userMenu) return;
    const close = (e: MouseEvent) => {
      if (!userRef.current?.contains(e.target as Node)) setUserMenu(false);
    };
    // Fase capture supaya Esc ini menutup menu akun dulu, tidak ikut menutup laci HP.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setUserMenu(false);
      userButton.current?.focus();
    };
    // Fokus keyboard yang keluar dari menu (misalnya Tab ke ⋯ chat lalu Hapus) juga menutupnya,
    // supaya menu tidak tertinggal terbuka di belakang dialog.
    const leave = (e: FocusEvent) => {
      if (!userRef.current?.contains(e.target as Node)) setUserMenu(false);
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("focusin", leave);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("focusin", leave);
    };
  }, [userMenu]);

  const groups = new Map<string, Conversation[]>();
  for (const c of conversations) {
    const g = groupLabel(c.updated_at);
    groups.set(g, [...(groups.get(g) ?? []), c]);
  }

  return (
    <aside className={`sidebar${collapsed ? " collapsed" : ""}`} style={collapsed ? undefined : { width }}>
      <div className="side-top">
        <button type="button" className="brand" onClick={onNewChat} title="Bakase">
          <span className="ribbon" aria-hidden>
            <img src="/brand/mascot.png" alt="" />
          </span>
          {!collapsed && <span className="side-brand">Bakase</span>}
        </button>
        <button type="button" className="icon-btn" aria-label={collapsed ? "Buka sidebar" : "Tutup sidebar"} onClick={onToggle}>
          <SidebarSimpleIcon size={18} />
        </button>
      </div>

      <nav className="side-actions">
        <button type="button" className="side-row" onClick={onNewChat} title="Chat baru">
          <NotePencilIcon size={18} /> {!collapsed && <span>Chat baru</span>}
        </button>
        <button type="button" className="side-row" onClick={onSearch} title="Cari (Ctrl+K)">
          <MagnifyingGlassIcon size={18} />
          {!collapsed && (
            <>
              <span>Cari</span>
              <kbd>Ctrl K</kbd>
            </>
          )}
        </button>
        {PAGES.filter((p) => p.id !== "apps" || showApps).map(({ id, label, Icon }) => (
          <button
            key={id}
            type="button"
            className={`side-row${page === id ? " active" : ""}`}
            onClick={() => onPage(id)}
            title={label}
            aria-current={page === id ? "page" : undefined}
          >
            <Icon size={18} /> {!collapsed && <span>{label}</span>}
          </button>
        ))}
      </nav>

      {!collapsed && (
        <div className="side-list">
          {conversations.length === 0 && <p className="side-empty">Belum ada percakapan.</p>}
          {GROUP_ORDER.filter((g) => groups.has(g)).map((g) => (
            <section key={g}>
              <h3>{g}</h3>
              {groups.get(g)!.map((c) => (
                <ConversationItem
                  key={c.id}
                  c={c}
                  active={c.id === activeId}
                  onSelect={() => onSelect(c.id)}
                  onRename={(t) => onRename(c.id, t)}
                  onDelete={() => onDelete(c.id)}
                />
              ))}
            </section>
          ))}
        </div>
      )}

      <div className="side-user" ref={userRef}>
        {infoUpdate !== null && onInfoUpdate && (
          <InfoUpdateRow baru={infoUpdate} collapsed={collapsed} terbuka={infoTerbuka} onOpen={(row) => (setUserMenu(false), onInfoUpdate({ anchor: row, tempat: collapsed ? "samping" : "atas", returnFocus: userButton.current }))} />
        )}
        <button ref={userButton} type="button" className="side-row user-btn" aria-expanded={userMenu} onClick={() => setUserMenu((m) => !m)} title={user.email}>
          <span className="avatar">{initials(user.name)}</span>
          {!collapsed && (
            <span className="user-text">
              <span className="user-name">{user.name}</span>
              <span className="user-dept">{departmentList(user.departments, user.department).join(", ") || (user.role === "admin" ? "Admin" : "")}</span>
            </span>
          )}
        </button>
        {userMenu && (
          <UserMenu
            user={user}
            onAdmin={() => (setUserMenu(false), onAdmin())}
            onPassword={() => (setUserMenu(false), onPassword())}
            onLogout={() => (setUserMenu(false), onLogout())}
          />
        )}
      </div>
    </aside>
  );
}
