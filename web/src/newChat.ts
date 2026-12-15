/** "Chat baru" (atau logo) saat halaman lain terbuka dan chat yang tampil belum dimulai cukup
 * kembali ke chat itu, supaya draf dan lampirannya tidak hilang. Di desktop tidak ada lagi tautan
 * "Kembali ke chat" selama sidebar terbuka. */
export function newChatKeepsDraft(view: string, activeId: string | null): boolean {
  return view !== "chat" && activeId === null;
}
