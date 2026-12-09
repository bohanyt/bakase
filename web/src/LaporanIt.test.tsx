import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { AppsPage } from "./AppsPage";
import { KotakUnggah, DaftarPekerjaan } from "./LaporanItPage";
import { SambunganGlpiBox, StatusGlpi } from "./LaporanItGlpi";
import { KartuTinjau, RingkasanKirim, StatusJob, TinjauPekerjaan } from "./LaporanItReview";
import { TinjauRapat } from "./LaporanItRapat";
import { KepalaDaftar, UlangProses } from "./LaporanItWa";
import { RapatRow } from "./FilesPage";
import { PART_BYTES } from "./api";
import { masalahFile, unggahLaporan } from "./laporanItApi";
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
    expect(masalahFile("Percobaan.ZIP", 20)).toBeNull();
    expect(masalahFile("Percobaan.txt", 20)).toBeNull();
    expect(masalahFile("Rapat.MKV", 20)).toBeNull();
    expect(masalahFile("Rapat.vtt", 20)).toBeNull();
    expect(masalahFile("Rapat.mp4", 9 * 1024 ** 3)).toMatch(/8 GB/);
    expect(masalahFile("Rapat.docx", 20)).toMatch(/.vtt/);
    expect(masalahFile("Rapat.pdf", 20)).toMatch(/rekaman rapat/);
    expect(hasil).toContain("Rekaman rapat .mp4 .mkv .m4a");
  });

  it("menawarkan Tarik ulang di atas daftar chat dan menjelaskan tanggal di kanan", () => {
    const hasil = renderToStaticMarkup(<KepalaDaftar sejak="19 Nov" jumlah={12} memuat={false} disabled={false} onUlang={vi.fn()} />);
    expect(hasil).toContain(">Tarik ulang</button>");
    expect(hasil).toContain("12 chat aktif sejak 19 Nov. Tanggal di kanan adalah pesan terakhirnya.");
    const kosong = renderToStaticMarkup(<KepalaDaftar sejak="19 Nov" jumlah={0} memuat disabled onUlang={vi.fn()} />);
    expect(kosong).toContain("Tidak ada chat yang aktif sejak 19 Nov.");
    expect(kosong).toContain("Membaca daftar chat…");
    expect(kosong).toContain("disabled");
  });

  it("menawarkan Proses ulang untuk chat yang sama dan menjelaskan draf lama yang diganti", () => {
    const hasil = renderToStaticMarkup(<UlangProses jumlah={2} rentang="19–20 Nov" disabled={false} onUlang={vi.fn()} />);
    expect(hasil).toContain(">Proses ulang 2 chat</button>");
    expect(hasil).toContain("Ambil lagi pesan 19–20 Nov dari 2 chat yang sama.");
    expect(hasil).toContain("belum dikirim diganti");
    expect(renderToStaticMarkup(<UlangProses jumlah={1} rentang="19 Nov" disabled onUlang={vi.fn()} />)).toContain("disabled");
  });

  it("memperlihatkan status pekerjaan dan kemajuan unggahan", () => {
    const hasil = renderToStaticMarkup(<DaftarPekerjaan jobs={[
      { ...job, status: "mengunggah", diterima: 32 },
      { ...job, id: "b".repeat(32), status: "gagal", alasan: "Ekspor tidak terbaca." },
    ]} progress={{ id: job.id, byte: 62 }} disabled={false} onBuka={vi.fn()} onHapus={vi.fn()} />);
    expect(hasil).toContain("Mengunggah 62%");
    expect(hasil).toContain("Gagal · Ekspor tidak terbaca.");
    expect(hasil).toContain("Hapus Percobaan");
  });

  it("memberi tutorial dengan label GLPI dan hanya membuka form token saat diperlukan", () => {
    const props = { onHubungkan: vi.fn(), onPutuskan: vi.fn() };
    const hasil = renderToStaticMarkup(<SambunganGlpiBox {...props} sambungan={{ terhubung: false, nama: null }} />);
    expect(hasil).toContain('type="password"');
    expect(hasil).toContain("Cara mendapatkan token (1 menit)");
    expect(hasil).toMatch(/My settings.*Remote access keys.*Regenerate.*API token.*Save/);
    const terhubung = renderToStaticMarkup(<SambunganGlpiBox {...props} sambungan={{ terhubung: true, nama: "akun-uji" }} />);
    expect(terhubung).toContain("akun-uji");
    expect(terhubung).toContain("Ganti token");
    expect(terhubung).not.toContain('type="password"');
  });

  it("menaruh status GLPI di kepala dan membuka form token tanpa baris status ganda", () => {
    const status = renderToStaticMarkup(<StatusGlpi nama="akun-uji" buka={false} onBuka={vi.fn()} />);
    expect(status).toContain("GLPI: <strong>akun-uji</strong>");
    expect(status).toContain("Ganti token");
    expect(renderToStaticMarkup(<StatusGlpi nama="akun-uji" buka onBuka={vi.fn()} />)).toContain("Batal");
    const form = renderToStaticMarkup(<SambunganGlpiBox
      sambungan={{ terhubung: true, nama: "akun-uji" }}
      onHubungkan={vi.fn()}
      onPutuskan={vi.fn()}
      onTutup={vi.fn()}
    />);
    expect(form).toContain('type="password"');
    expect(form).toContain("Putuskan sambungan GLPI");
    expect(form).not.toContain("GLPI terhubung sebagai");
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
    const yakin = renderToStaticMarkup(<KartuTinjau job={job.id} kartu={{ ...kartu, ragu: false }} nomor={101} dibuang={false} />);
    expect(yakin).not.toContain('class="laporan-ragu"');
    expect(yakin).toContain("https://glpi.example.com/front/ticket.form.php?id=101");
  });

  it("menampilkan kartu rapat dengan pemutar per menit, kartu sensitif disembunyikan, dan tombol simpan", () => {
    const hasil = renderToStaticMarkup(<TinjauRapat detail={{ ...detail, pekerjaan: jobRapat, kartu: [], rapat }} sibuk={false} onSimpan={vi.fn()} onUlang={vi.fn()} onHapus={vi.fn()} />);
    expect(hasil).toContain("Rekaman rapat · 52 menit");
    expect(hasil).toContain("Poin uji pertama");
    expect(hasil).toContain("Kartu (2)");
    expect(hasil).toContain("Putar menit 8–9");
    expect(hasil).toContain('class="laporan-ragu">Ragu: hanya disebut sekali</span>');
    expect(hasil).not.toContain("Kredensial (disembunyikan)");
    expect(hasil).toContain("1 bagian yang membahas kredensial disembunyikan otomatis.");
    expect(hasil).toContain("Tidak jelas di rekaman: menit 40–41.");
    expect(hasil).toContain('src="/api/laporan-it/pekerjaan/' + job.id + '/audio"');
    expect(hasil).toContain("Simpan 2 kartu");
    expect(hasil).toContain("Unduh transkrip");
    expect(hasil).not.toContain("Unduh kartu");
    const tersimpan = renderToStaticMarkup(<TinjauRapat detail={{ ...detail, pekerjaan: { ...jobRapat, status: "tersimpan", dibuang: 1 }, kartu: [], buang: ["k001"], rapat: { ...rapat, audio: false } }} sibuk={false} onSimpan={vi.fn()} onUlang={vi.fn()} onHapus={vi.fn()} />);
    expect(tersimpan).toContain("Tersimpan · 1 kartu");
    expect(tersimpan).toContain("Kartu (1)");
    expect(tersimpan).toContain("Unduh kartu");
    expect(tersimpan).not.toContain("Simpan 1 kartu");
    expect(tersimpan).not.toContain("<audio");
    expect(tersimpan).not.toContain("Buang");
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
