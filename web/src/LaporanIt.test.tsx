import { isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { AppsPage } from "./AppsPage";
import { ConfirmDialog } from "./ConfirmDialog";
import { BagianLaporan, KotakUnggah, DaftarPekerjaan } from "./LaporanItPage";
import { DialogGlpi, SambunganGlpiBox, StatusGlpi } from "./LaporanItGlpi";
import { KartuTinjau, RingkasanKirim, StatusJob, TinjauPekerjaan, TombolBuang } from "./LaporanItReview";
import { TinjauRapat } from "./LaporanItRapat";
import { BarisChat, KepalaDaftar, UlangProses } from "./LaporanItWa";
import { RapatRow } from "./FilesPage";
import { PART_BYTES } from "./api";
import { masalahFile, unggahLaporan } from "./laporanItApi";
import { konfirmasiHapus } from "./laporanItHapus";
import type { DetailPekerjaan, HasilRapat, KartuTiket, Pekerjaan } from "./laporanItApi";

const job: Pekerjaan = {
  id: "a".repeat(32), nama: "Percobaan", jenis: "zip", status: "siap_dicek", mengirim: false,
  ukuran: 100, diterima: 100, jumlah: 1, ragu: 1, terkirim: 0, dibuang: 0, alasan: null, langkah: null,
  dibuat: 1768208400, diperbarui: 1768208400,
};

const kartu: KartuTiket = {
  id: "2026-01-12-1234567890123456", tanggal: "2026-01-12", judul: "Periksa perangkat",
  mulai: "09:00", selesai: "09:05", kategori: "Hardware", status: "selesai", ragu: true, foto: true, link: 2,
};

const detail: DetailPekerjaan = {
  pekerjaan: job, kartu: [kartu], pengirim: [], pilihan_awal: null, buang: null, hasil: null, bisa_diulang: false, rapat: null,
};

const rapat: HasilRapat = {
  ringkasan: ["Poin uji pertama"],
  kartu: [
    { id: "k001", jenis: "keputusan", judul: "Keputusan uji", isi: "Isi kartu uji.", menit_mulai: 8, menit_selesai: 9, ragu: false, alasan_ragu: "", sensitif: false },
    { id: "k002", jenis: "istilah", judul: "Istilah uji", isi: "Penjelasan uji.", menit_mulai: 27, menit_selesai: 27, ragu: true, alasan_ragu: "hanya disebut sekali", sensitif: false },
    { id: "k003", jenis: "info", judul: "Kredensial (disembunyikan)", isi: "Membahas kredensial.", menit_mulai: 31, menit_selesai: 33, ragu: false, alasan_ragu: "", sensitif: true },
  ],
  tidak_jelas: [{ menit_mulai: 40, menit_selesai: 41 }],
  sumber: ["A/track2", "B/track2"],
  durasi: 52 * 60,
  audio: true,
};
const jobRapat: Pekerjaan = { ...job, jenis: "rekaman", nama: "Rapat uji", jumlah: 2, ragu: 1 };

const aksi = { onPilih: vi.fn(), onKirim: vi.fn(), onUlang: vi.fn(), onHapus: vi.fn() };

type Elemen = ReactElement<Record<string, unknown>>;
/** Elemen pertama di pohon hasil komponen (tanpa menjalankan komponen anak) yang cocok. */
function cari(node: ReactNode, cocok: (el: Elemen) => boolean): Elemen | undefined {
  if (Array.isArray(node)) {
    for (const anak of node) {
      const hasil = cari(anak, cocok);
      if (hasil) return hasil;
    }
    return undefined;
  }
  if (!isValidElement(node)) return undefined;
  const el = node as Elemen;
  return cocok(el) ? el : cari(el.props.children as ReactNode, cocok);
}

describe("Aplikasi Laporan IT", () => {
  it("membuka kartu yang siap lewat tombol dan menandai aplikasi yang masih disiapkan", () => {
    const hasil = renderToStaticMarkup(<AppsPage apps={[
      { id: "laporan-it", name: "Laporan IT", description: "Tiket dari ekspor WhatsApp.", ready: true },
      { id: "counting-app", name: "Counting app", description: "Olah Excel.", ready: false },
    ]} />);
    expect(hasil).toContain('type="button" class="app-card app-card-open"');
    expect(hasil).toContain("Laporan IT");
    expect(hasil).toContain("Counting app");
    expect(hasil).toContain("Disiapkan");
  });

  it("menawarkan satu kotak unggah dan memberi pesan untuk jenis file yang menyusul", () => {
    const hasil = renderToStaticMarkup(<KotakUnggah onUnggah={vi.fn()} />);
    expect(hasil.match(/type="file"/g)).toHaveLength(1);
    expect(hasil).toContain("Tarik file ke sini atau pilih file");
    expect(hasil).toContain("Keterangan (opsional)");
    expect(hasil).toContain("Rekaman rapat .mp4 .mkv .m4a");
    expect(masalahFile("Percobaan.ZIP", 20)).toBeNull();
    expect(masalahFile("Percobaan.txt", 20)).toBeNull();
    expect(masalahFile("Rapat.MKV", 20)).toBeNull();
    expect(masalahFile("Rapat.vtt", 20)).toBeNull();
    expect(masalahFile("Rapat.mp4", 9 * 1024 ** 3)).toMatch(/8 GB/);
    expect(masalahFile("Rapat.docx", 20)).toMatch(/.vtt/);
    expect(masalahFile("Rapat.pdf", 20)).toMatch(/rekaman rapat/);
  });

  it("menawarkan Tarik ulang di atas daftar chat dengan jumlah chat yang aktif", () => {
    const hasil = renderToStaticMarkup(<KepalaDaftar sejak="19 Nov" jumlah={12} memuat={false} disabled={false} onUlang={vi.fn()} />);
    expect(hasil).toContain(">Tarik ulang</button>");
    expect(hasil).toContain("12 chat aktif sejak 19 Nov.");
    expect(hasil).not.toContain("Tanggal di kanan");
    const kosong = renderToStaticMarkup(<KepalaDaftar sejak="19 Nov" jumlah={0} memuat disabled onUlang={vi.fn()} />);
    expect(kosong).toContain("Tidak ada chat yang aktif sejak 19 Nov.");
    expect(kosong).toContain("Membaca daftar chat…");
    expect(kosong).toContain("disabled");
  });

  it("menulis nama chat utuh di baris pertama, pesan terakhir dan belum dibaca di baris kedua", () => {
    const hasil = renderToStaticMarkup(
      <BarisChat chat={{ nama: "Helpdesk Pabrik Timur", terakhir: "2026-12-14", belumDibaca: true }} dicentang={false} disabled={false} onCentang={vi.fn()} />,
    );
    expect(hasil).toContain('<span class="laporan-wa-teks"><span class="laporan-wa-nama">Helpdesk Pabrik Timur</span><span class="laporan-meta">');
    expect(hasil).toContain('terakhir 14 Des · <span class="laporan-ragu">belum dibaca</span>');
    const dibaca = renderToStaticMarkup(
      <BarisChat chat={{ nama: "Review Lab", terakhir: "2026-12-14", belumDibaca: false }} dicentang disabled={false} onCentang={vi.fn()} />,
    );
    expect(dibaca).toContain("checked");
    expect(dibaca).not.toContain("belum dibaca");
    expect(dibaca).not.toContain(" · ");
  });

  it("memecah WhatsApp Web, Unggah file, dan Pekerjaan jadi tab, dengan bagian lain tetap terpasang", () => {
    const hasil = renderToStaticMarkup(
      <BagianLaporan bagian="pekerjaan" onBagian={vi.fn()} sempit jumlah={8} wa={<p>tarik</p>} unggah={<p>unggah</p>} pekerjaan={<p>daftar</p>} />,
    );
    expect(hasil).toContain('role="tablist" aria-label="Bagian Laporan IT"');
    expect(hasil.match(/role="tab"/g)).toHaveLength(3);
    expect(hasil).toContain(">WhatsApp Web</button>");
    expect(hasil).toContain(">Unggah file</button>");
    expect(hasil).toContain('aria-selected="true" aria-controls="laporan-bagian-pekerjaan">Pekerjaan <span class="tab-count">8</span>');
    expect(hasil).toContain('class="laporan-bagian" data-bagian="pekerjaan"');
    // Bagian yang tidak dipilih hanya disembunyikan CSS, jadi tarikan yang berjalan tidak terputus.
    expect(hasil).toContain('data-isi="wa" role="tabpanel" aria-labelledby="laporan-tab-wa"><p>tarik</p>');
    expect(hasil).toContain('data-isi="unggah" role="tabpanel" aria-labelledby="laporan-tab-unggah"><p>unggah</p>');
  });

  it("di panel lebar dan di luar panel ditumpuk tanpa tab, dengan susunan yang sama", () => {
    const lebar = renderToStaticMarkup(
      <BagianLaporan bagian="wa" onBagian={vi.fn()} sempit={false} jumlah={8} wa={<p>tarik</p>} unggah={<p>unggah</p>} pekerjaan={<p>daftar</p>} />,
    );
    expect(lebar).not.toContain("tablist");
    expect(lebar).not.toContain("tabpanel");
    expect(lebar).not.toContain("data-bagian");
    expect(lebar).toContain('data-isi="wa"><p>tarik</p>');
    // Tanpa WhatsApp Web bagiannya disembunyikan, tetapi unggahan tetap di tempat yang sama, jadi
    // kotak unggah tidak dipasang ulang saat WhatsApp Web siap.
    const tanpaWa = renderToStaticMarkup(
      <BagianLaporan bagian="wa" onBagian={vi.fn()} sempit jumlah={8} wa={undefined} unggah={<p>unggah</p>} pekerjaan={<p>daftar</p>} />,
    );
    expect(tanpaWa).not.toContain("tablist");
    expect(tanpaWa).not.toContain("data-bagian");
    expect(tanpaWa).toContain('<div id="laporan-bagian-wa" data-isi="wa" hidden=""></div>');
    expect(tanpaWa).toContain('data-isi="unggah"><p>unggah</p>');
    expect(tanpaWa).toContain('data-isi="pekerjaan"><p>daftar</p>');
  });

  it("menawarkan Proses ulang untuk chat yang sama dan menjelaskan draf lama yang diganti", () => {
    const hasil = renderToStaticMarkup(<UlangProses jumlah={2} rentang="19–20 Nov" disabled={false} onUlang={vi.fn()} />);
    expect(hasil).toContain(">Proses ulang 2 chat</button>");
    expect(hasil).toContain("Ambil lagi pesan 19–20 Nov dari 2 chat yang sama.");
    expect(hasil).toContain("belum dikirim diganti");
    expect(renderToStaticMarkup(<UlangProses jumlah={1} rentang="19 Nov" disabled onUlang={vi.fn()} />)).toContain("disabled");
  });

  it("memperlihatkan status pekerjaan, kemajuan unggahan, dan titik hanya untuk yang menunggu kamu", () => {
    const hasil = renderToStaticMarkup(<DaftarPekerjaan jobs={[
      { ...job, status: "mengunggah", diterima: 32 },
      { ...job, id: "b".repeat(32), status: "gagal", alasan: "Ekspor tidak terbaca." },
      { ...job, id: "c".repeat(32), nama: "Menunggu" },
      { ...job, id: "d".repeat(32), nama: "Sedang dikirim", mengirim: true, langkah: "Mengirim tiket 1 dari 2" },
      { ...job, id: "e".repeat(32), nama: "Pilih nama", status: "perlu_pilih_nama" },
      { ...job, id: "f".repeat(32), nama: "Sudah", status: "terkirim", terkirim: 1 },
    ]} progress={{ id: job.id, byte: 62 }} disabled={false} onBuka={vi.fn()} onHapus={vi.fn()} />);
    expect(hasil).toContain("Mengunggah 62%");
    expect(hasil).toContain("Gagal · Ekspor tidak terbaca.");
    expect(hasil).toContain("6 pekerjaan · 2 perlu kamu cek");
    expect(hasil.match(/class="laporan-titik"/g)).toHaveLength(2);
    expect(hasil.match(/<progress /g)).toHaveLength(2);
    // Seluruh baris membuka pekerjaan; tidak ada tombol Buka, hapus hanya ikon di pekerjaan gagal.
    expect(hasil.match(/class="laporan-job-buka"/g)).toHaveLength(6);
    expect(hasil).not.toContain(">Buka<");
    expect(hasil.match(/aria-label="Hapus /g)).toHaveLength(1);
    expect(hasil).toContain('aria-label="Hapus Percobaan"');
  });

  it("menghapus pekerjaan lewat dialog konfirmasi aplikasi, bukan window.confirm", () => {
    // SSR tidak menjalankan state atau event dialog; yang diuji: tombol hapus di daftar, isi dialog
    // yang dipakai halaman, dan bahwa window.confirm tidak tersentuh di sepanjang jalur itu.
    const confirm = vi.fn(() => { throw new Error("window.confirm tidak boleh dipakai"); });
    vi.stubGlobal("confirm", confirm);
    try {
      const gagal: Pekerjaan = { ...job, id: "b".repeat(32), status: "gagal", alasan: "Ekspor tidak terbaca." };
      const jalankan = vi.fn();
      let konfirmasi: ReturnType<typeof konfirmasiHapus> | undefined;
      const onHapus = vi.fn((_id: string, tombol: HTMLElement) => { konfirmasi = konfirmasiHapus(tombol, jalankan); });
      const daftar = DaftarPekerjaan({ jobs: [job, gagal], progress: null, disabled: false, onBuka: vi.fn(), onHapus });
      const tombol = cari(daftar, (el) => el.props["aria-label"] === "Hapus Percobaan")!;
      const pembuka = { focus: vi.fn() } as unknown as HTMLElement;
      (tombol.props.onClick as (e: { currentTarget: HTMLElement }) => void)({ currentTarget: pembuka });
      expect(onHapus).toHaveBeenCalledWith(gagal.id, pembuka);

      const dialog = renderToStaticMarkup(<ConfirmDialog confirmation={konfirmasi!} onClose={vi.fn()} />);
      expect(dialog).toMatch(/<dialog class="confirm-dialog" role="alertdialog" aria-labelledby="[^"]+" aria-describedby="[^"]+">/);
      expect(dialog).toContain('class="confirm-title">Hapus pekerjaan ini?</h2>');
      expect(dialog).toContain("File dan draf di Bakase akan dihapus.");
      expect(dialog).toContain('<button value="cancel" autofocus="">Batal</button>');
      expect(dialog).toContain('class="confirm-ok danger" value="ok">Hapus</button>');
      expect(konfirmasi!.anchor).toBe(pembuka);
      expect(jalankan).not.toHaveBeenCalled();
      expect(confirm).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("memberi tahu kalau status GLPI gagal dimuat, dengan Coba lagi, di daftar maupun tinjauan", () => {
    const pesan = "Penyimpanan token di server belum siap. Hubungi admin IT.";
    const onCobaLagi = vi.fn();
    const gagal = renderToStaticMarkup(<StatusGlpi sambungan={null} galat={pesan} onCobaLagi={onCobaLagi} onBuka={vi.fn()} />);
    expect(gagal).toBe(
      `<p class="laporan-meta laporan-status-glpi laporan-status-galat" role="alert">Status GLPI gagal dimuat: ${pesan} · <button type="button" class="laporan-tautan">Coba lagi</button></p>`,
    );
    const tombol = cari(StatusGlpi({ sambungan: null, galat: pesan, onCobaLagi, onBuka: vi.fn() }), (el) => el.type === "button")!;
    (tombol.props.onClick as () => void)();
    expect(onCobaLagi).toHaveBeenCalledOnce();
    // Data sambungan yang sudah ada tetap ditampilkan; galat hanya menggantikan status yang tidak diketahui.
    const lama = renderToStaticMarkup(<StatusGlpi sambungan={{ terhubung: true, nama: "akun-uji" }} galat={pesan} onCobaLagi={onCobaLagi} onBuka={vi.fn()} />);
    expect(lama).toContain("GLPI: <strong>akun-uji</strong>");
    expect(lama).not.toContain("role=\"alert\"");

    const tinjau = renderToStaticMarkup(<TinjauPekerjaan {...aksi} detail={detail} sibuk={false} terhubung={false}
      glpi={<StatusGlpi sambungan={null} galat={pesan} onCobaLagi={onCobaLagi} onBuka={vi.fn()} />} />);
    expect(tinjau).toContain('role="alert">Status GLPI gagal dimuat: ' + pesan + ' · <button type="button" class="laporan-tautan">Coba lagi</button>');
    expect(tinjau).not.toContain("GLPI belum terhubung");
    expect(tinjau).toMatch(/<button type="button" class="laporan-tombol utama" disabled="">Kirim 1 tiket<\/button>/);
  });

  it("menaruh status GLPI di kepala dan membuka form token di dialog", () => {
    const terhubung = renderToStaticMarkup(<StatusGlpi sambungan={{ terhubung: true, nama: "akun-uji" }} onBuka={vi.fn()} />);
    expect(terhubung).toContain("GLPI: <strong>akun-uji</strong>");
    expect(terhubung).toContain('aria-haspopup="dialog">Ganti token</button>');
    const belum = renderToStaticMarkup(<StatusGlpi sambungan={{ terhubung: false, nama: null }} onBuka={vi.fn()} />);
    expect(belum).toContain("GLPI belum terhubung");
    expect(belum).toContain('aria-haspopup="dialog">Hubungkan</button>');
    const onBuka = vi.fn();
    const pembuka = {} as HTMLElement;
    const tombol = cari(StatusGlpi({ sambungan: null, onBuka }), (el) => el.type === "button")!;
    (tombol.props.onClick as (e: { currentTarget: HTMLElement }) => void)({ currentTarget: pembuka });
    expect(onBuka).toHaveBeenCalledWith(pembuka);

    const props = { onHubungkan: vi.fn(), onPutuskan: vi.fn() };
    const dialog = renderToStaticMarkup(<DialogGlpi {...props} pembuka={pembuka} onTutup={vi.fn()} sambungan={{ terhubung: false, nama: null }} />);
    const judul = dialog.match(/<dialog class="laporan-dialog" aria-labelledby="([^"]+)">/);
    expect(judul).not.toBeNull();
    expect(dialog).toContain(`<h3 id="${judul?.[1]}">Hubungkan GLPI</h3>`);
    expect(dialog).toContain('aria-label="Tutup"');
    expect(dialog).toContain('type="password"');
  });

  it("memberi tutorial GLPI yang tertutup dulu dan Putuskan hanya saat terhubung", () => {
    const props = { onHubungkan: vi.fn(), onPutuskan: vi.fn() };
    const hasil = renderToStaticMarkup(<SambunganGlpiBox {...props} sambungan={{ terhubung: false, nama: null }} />);
    expect(hasil).toContain('type="password"');
    expect(hasil).toContain('<details class="laporan-tutorial laporan-tutorial-glpi"><summary>Cara mendapatkan token (1 menit)</summary>');
    expect(hasil).toMatch(/My settings.*Remote access keys.*Regenerate.*API token.*Save/);
    expect(hasil).not.toContain("Putuskan sambungan GLPI");
    const terhubung = renderToStaticMarkup(<SambunganGlpiBox {...props} sambungan={{ terhubung: true, nama: "akun-uji" }} />);
    expect(terhubung).toContain("Ganti token GLPI");
    expect(terhubung).toContain('type="password"');
    expect(terhubung).toContain("Putuskan sambungan GLPI");
  });

  it("mempertahankan form token ketika status sambungan gagal dimuat", () => {
    const pesan = "Penyimpanan token di server belum siap. Hubungi admin IT.";
    const hasil = renderToStaticMarkup(<SambunganGlpiBox
      sambungan={null}
      galatMuat={pesan}
      onCobaLagi={vi.fn()}
      onHubungkan={vi.fn()}
      onPutuskan={vi.fn()}
    />);
    expect(hasil).toContain('type="password"');
    expect(hasil).toContain(pesan);
    expect(hasil).toContain("Coba lagi");
  });

  it("memilih nama yang diingat dan menampilkan tindakan Ini saya", () => {
    const hasil = renderToStaticMarkup(<TinjauPekerjaan {...aksi} sibuk={false} terhubung detail={{
      ...detail, pekerjaan: { ...job, status: "perlu_pilih_nama" }, kartu: [],
      pengirim: ["Akun A", "Akun B"], pilihan_awal: "Akun B",
    }} />);
    expect(hasil).toMatch(/<input[^>]*checked=""[^>]*value="Akun B"/);
    expect(hasil).toContain("Ini saya");
  });

  it("menampilkan bukti, status, dan ragu pada kartu serta jumlah tiket yang akan dikirim", () => {
    const hasil = renderToStaticMarkup(<TinjauPekerjaan {...aksi} detail={detail} sibuk={false} terhubung />);
    expect(hasil).toContain("/foto/" + kartu.id);
    expect(hasil).toContain("Hardware · Selesai");
    expect(hasil).toContain("09:00–09:05");
    expect(hasil).toContain("2 link");
    expect(hasil).toContain('class="laporan-ragu">Ragu</span>');
    const ragu = renderToStaticMarkup(<KartuTinjau job={job.id} kartu={{ ...kartu, alasan_ragu: "Bukti terbatas" }} dibuang={false} />);
    expect(ragu).toContain('class="laporan-ragu">Ragu: Bukti terbatas</span>');
    expect(hasil).toContain("Buang");
    expect(hasil).toContain("Kirim 1 tiket");
    expect(hasil).toContain('class="laporan-ragu">1 ragu</span>, cek dulu sebelum kirim');
    const semuaDibuang = renderToStaticMarkup(<TinjauPekerjaan {...aksi} detail={{ ...detail, buang: [kartu.id] }} sibuk={false} terhubung />);
    expect(semuaDibuang).not.toContain("cek dulu sebelum kirim");
    const yakin = renderToStaticMarkup(<KartuTinjau job={job.id} kartu={{ ...kartu, ragu: false }} nomor={101} dibuang={false} />);
    expect(yakin).not.toContain('class="laporan-ragu"');
    expect(yakin).toContain("https://glpi.example.com/front/ticket.form.php?id=101");
  });

  it("membuang tiket lewat tombol tekan bernama tetap dan menghitung ulang yang ragu di baris kirim", () => {
    const onBuang = vi.fn();
    expect(renderToStaticMarkup(<TombolBuang dibuang={false} onBuang={onBuang} />))
      .toBe('<button type="button" class="laporan-buang" aria-label="Buang" aria-pressed="false"><span aria-hidden="true">Buang</span></button>');
    expect(renderToStaticMarkup(<TombolBuang dibuang onBuang={onBuang} />))
      .toBe('<button type="button" class="laporan-buang" aria-label="Buang" aria-pressed="true"><span aria-hidden="true">Dibuang · Batal</span></button>');
    (TombolBuang({ dibuang: false, onBuang }).props.onClick as () => void)();
    (TombolBuang({ dibuang: true, onBuang }).props.onClick as () => void)();
    expect(onBuang.mock.calls).toEqual([[true], [false]]);
    expect(renderToStaticMarkup(<KartuTinjau job={job.id} kartu={kartu} dibuang={false} />)).not.toContain("laporan-buang");

    // Lewat TinjauPekerjaan: setiap tiket yang bisa dikirim punya tombol Buang yang belum ditekan.
    const tiga: DetailPekerjaan = { ...detail, kartu: [kartu, { ...kartu, id: "k2", judul: "Kedua" }, { ...kartu, id: "k3", ragu: false }] };
    const awal = renderToStaticMarkup(<TinjauPekerjaan {...aksi} detail={tiga} sibuk={false} terhubung />);
    expect(awal.match(/aria-label="Buang" aria-pressed="false"/g)).toHaveLength(3);
    expect(awal).not.toContain('aria-label="Buang" aria-pressed="true"');
    expect(awal).toContain('class="laporan-ragu">2 ragu</span>, cek dulu sebelum kirim');
    expect(awal).toContain("Kirim 3 tiket");
    expect(awal).toContain('Tiket GLPI <span class="tab-count">3</span>');
    expect(awal).toContain('Dibuang <span class="tab-count">0</span>');
    // Pilihan buang yang tersimpan (detail.buang) memakai hitungan yang sama: ragu dan Kirim turun satu.
    const sesudah = renderToStaticMarkup(<TinjauPekerjaan {...aksi} detail={{ ...tiga, buang: [kartu.id] }} sibuk={false} terhubung />);
    expect(sesudah).toContain('class="laporan-ragu">1 ragu</span>, cek dulu sebelum kirim');
    expect(sesudah).toContain("Kirim 2 tiket");
    expect(sesudah).toContain('Dibuang <span class="tab-count">1</span>');
    expect(sesudah.match(/aria-label="Buang" aria-pressed="false"/g)).toHaveLength(2);
  });

  it("menampilkan kartu rapat dengan pemutar per menit, kartu sensitif disembunyikan, dan tombol simpan", () => {
    const hasil = renderToStaticMarkup(<TinjauRapat detail={{ ...detail, pekerjaan: jobRapat, kartu: [], rapat }} sibuk={false} onSimpan={vi.fn()} onUlang={vi.fn()} onHapus={vi.fn()} />);
    expect(hasil).toContain("Rekaman rapat · 52 menit");
    expect(hasil).toContain("Poin uji pertama");
    expect(hasil).toContain('Kartu <span class="tab-count">2</span>');
    expect(hasil).toContain("Putar menit 8–9");
    expect(hasil).toContain('class="laporan-ragu">Ragu: hanya disebut sekali</span>');
    expect(hasil).not.toContain("Kredensial (disembunyikan)");
    expect(hasil).toContain("1 bagian yang membahas kredensial disembunyikan otomatis.");
    expect(hasil).toContain("Tidak jelas di rekaman: menit 40–41.");
    // Rekaman diputar lewat tombol per kartu; pemutar bawaan browser tidak ditampilkan.
    expect(hasil).toContain('<audio preload="none" src="/api/laporan-it/pekerjaan/' + job.id + '/audio">');
    expect(hasil).not.toContain("controls");
    expect(hasil).not.toContain("Pemutar rekaman");
    expect(hasil).toContain("Simpan 2 kartu");
    expect(hasil).toContain("Unduh transkrip");
    expect(hasil).not.toContain("Unduh kartu");
    const tersimpan = renderToStaticMarkup(<TinjauRapat detail={{ ...detail, pekerjaan: { ...jobRapat, status: "tersimpan", dibuang: 1 }, kartu: [], buang: ["k001"], rapat: { ...rapat, audio: false } }} sibuk={false} onSimpan={vi.fn()} onUlang={vi.fn()} onHapus={vi.fn()} />);
    expect(tersimpan).toContain("Tersimpan · 1 kartu");
    expect(tersimpan).toContain('Kartu <span class="tab-count">1</span>');
    expect(tersimpan).toContain("Unduh kartu");
    expect(tersimpan).not.toContain("Simpan 1 kartu");
    expect(tersimpan).not.toContain("<audio");
    expect(tersimpan).not.toContain("laporan-buang");
    expect(tersimpan).not.toContain("laporan-putar");
  });

  it("menghitung kartu rapat yang ragu di samping tombol simpan", () => {
    const hasil = renderToStaticMarkup(<TinjauRapat detail={{ ...detail, pekerjaan: jobRapat, kartu: [], rapat }} sibuk={false} onSimpan={vi.fn()} onUlang={vi.fn()} onHapus={vi.fn()} />);
    expect(hasil).toContain('class="laporan-ragu">1 ragu</span>, cek dulu sebelum simpan');
    const dibuang = renderToStaticMarkup(<TinjauRapat detail={{ ...detail, pekerjaan: jobRapat, kartu: [], buang: ["k002"], rapat }} sibuk={false} onSimpan={vi.fn()} onUlang={vi.fn()} onHapus={vi.fn()} />);
    expect(dibuang).not.toContain("cek dulu sebelum simpan");
  });

  it("meringkas catatan hari yang dilewati menjadi satu baris dengan Rincian tertutup", () => {
    const hasil = renderToStaticMarkup(<TinjauPekerjaan {...aksi} sibuk={false} terhubung detail={{
      ...detail, hari_terkirim: 3, hari_nama_sama: 1, hari_media_hilang: 2, ditunda: "14 Des 16.00",
    }} />);
    expect(hasil).toContain(" · 3 hari sudah bertiket dilewati");
    const tombol = hasil.match(/<button type="button" class="laporan-tautan" aria-expanded="false" aria-controls="([^"]+)">Rincian<\/button>/);
    expect(tombol).not.toBeNull();
    expect(hasil).toContain(`<ul id="${tombol?.[1]}" class="laporan-meta laporan-rincian" hidden="">`);
    expect(hasil).toContain("<li>1 hari yang dilewati hanya cocok lewat nama chat.");
    expect(hasil).toContain("<li>2 hari punya foto yang tidak ikut di ekspor ini");
    expect(hasil).toContain("<li>Pesan sejak 14 Des 16.00 belum disusun");
    const hanyaTerkirim = renderToStaticMarkup(<TinjauPekerjaan {...aksi} sibuk={false} terhubung detail={{ ...detail, hari_terkirim: 3 }} />);
    expect(hanyaTerkirim).toContain(" · 3 hari sudah bertiket dilewati");
    expect(hanyaTerkirim).not.toContain(">Rincian</button>");
    expect(hanyaTerkirim).not.toContain("laporan-rincian");
  });

  it("menunjukkan langkah transkrip dan kartu rapat yang tersimpan di File Saya", () => {
    const proses = renderToStaticMarkup(<StatusJob job={{ ...jobRapat, status: "diproses", langkah: "Transkrip 1/4" }} />);
    expect(proses).toContain("Diproses · Transkrip 1/4");
    const baris = renderToStaticMarkup(<RapatRow job={{ ...jobRapat, status: "tersimpan", dibuang: 1 }} onBuka={vi.fn()} />);
    expect(baris).toContain("Rapat uji");
    expect(baris).toContain("1 kartu");
    expect(baris).toContain('href="/api/laporan-it/pekerjaan/' + job.id + '/kartu"');
    expect(baris).toContain('href="/api/laporan-it/pekerjaan/' + job.id + '/transkrip"');
  });

  it("menampilkan hitungan hasil parsial dan menyertakan ID pekerjaan saat kiriman tertunda", () => {
    const hasil = renderToStaticMarkup(<RingkasanKirim id={job.id} hasil={{
      tiket: { [kartu.id]: 101 }, dibuang: 1, ditolak: 0, tertunda: 1, dilewati: 0,
      foto: 1, link: 2, lampiran_gagal: 0,
    }} />);
    expect(hasil).toContain("1 tiket terkirim · 1 dibuang · 1 lampiran · 2 link · 1 tertunda");
    expect(hasil).toContain(job.id);
  });

  it("mengirim ekspor dengan potongan paling besar 8 MB pada pekerjaan yang sama", async () => {
    const mulai = { ...job, status: "mengunggah", ukuran: PART_BYTES + 2, diterima: 0 };
    const potongan: number[][] = [];
    const fetch = vi.fn(async () => Response.json(mulai, { status: 201 }));
    class XhrUji {
      upload = { onprogress: (_event: ProgressEvent) => {} };
      responseText = "";
      status = 200;
      url = "";
      ofset = 0;
      onload = () => {};

      open(_method: string, url: string) { this.url = url; }
      getResponseHeader() { return null; }
      setRequestHeader(nama: string, nilai: string) {
        if (nama === "X-Upload-Offset") this.ofset = Number(nilai);
      }
      send(body: Blob) {
        expect(this.url).toBe("/api/laporan-it/pekerjaan/" + job.id + "/parts");
        potongan.push([this.ofset, body.size]);
        this.responseText = JSON.stringify({ ...mulai, diterima: this.ofset + body.size });
        this.onload();
      }
    }
    vi.stubGlobal("fetch", fetch);
    vi.stubGlobal("XMLHttpRequest", XhrUji);
    try {
      const file = new File([new Uint8Array(PART_BYTES + 2)], "Percobaan.ZIP");
      const hasil = await unggahLaporan(file, "Ekspor uji", vi.fn(), vi.fn());
      expect(fetch).toHaveBeenCalledTimes(1);
      expect(potongan).toEqual([[0, PART_BYTES], [PART_BYTES, 2]]);
      expect(hasil.diterima).toBe(file.size);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
