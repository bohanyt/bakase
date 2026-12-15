import assert from "node:assert/strict";
import { test } from "node:test";
import { ApiError } from "./api.ts";
import { BERSAMAAN, antrean, gagalUpload } from "./unggahFileSaya.ts";

/** `sent`: semua byte sudah terkirim, jadi abort tidak lagi membatalkan (seperti XHR). */
type Job = { name: string; resolve: (id: string) => void; reject: (e: unknown) => void; aborted: boolean; sent: boolean };

function setup(simpan: (id: string) => Promise<void> = async () => {}) {
  const jobs: Job[] = [];
  const saved: string[] = [];
  const dibuang: string[] = [];
  const dihapus: string[] = [];
  const q = antrean({
    cek: (name) => (name.endsWith(".exe") ? "Jenis file ini belum bisa dilampirkan." : null),
    upload: (file) => {
      let job!: Job;
      const done = new Promise<{ id: string }>((resolve, reject) => {
        job = { name: file.name, resolve: (id) => resolve({ id }), reject, aborted: false, sent: false };
      });
      jobs.push(job);
      return {
        done,
        abort: () => {
          job.aborted = true;
          if (!job.sent) job.reject(new ApiError(0, "Unggahan dibatalkan."));
        },
      };
    },
    simpan: async (id) => {
      await simpan(id);
      saved.push(id);
    },
    buang: (id) => dibuang.push(id),
    hapus: (id) => dihapus.push(id),
  });
  return { q, jobs, saved, dibuang, dihapus };
}

const files = (n: number) => Array.from({ length: n }, (_, i) => new File(["x"], `f${i}.txt`));
const tick = () => new Promise((r) => setTimeout(r, 0));

test("upload berjalan paling banyak beberapa sekaligus, sisanya menunggu giliran", async () => {
  const { q, jobs, saved } = setup();
  let reloads = 0;
  q.onSaved(() => reloads++);
  q.tambah(files(5));
  assert.equal(jobs.length, BERSAMAAN);
  assert.equal(q.daftar().filter((u) => u.status === "antre").length, 5 - BERSAMAAN);
  jobs[0].resolve("a");
  await tick();
  assert.deepEqual(saved, ["a"]);
  assert.equal(reloads, 1);
  assert.equal(q.daftar().length, 4);
  assert.equal(jobs.length, BERSAMAAN + 1);
});

test("file yang ditolak sebelum upload langsung gagal tanpa Coba lagi", () => {
  const { q, jobs } = setup();
  q.tambah([new File(["x"], "program.exe")]);
  assert.equal(jobs.length, 0);
  assert.deepEqual(
    q.daftar().map((u) => [u.status, u.bisaUlang]),
    [["gagal", false]],
  );
});

test("Coba lagi hanya untuk gangguan jaringan, server, atau antrean penuh", () => {
  assert.equal(gagalUpload(new ApiError(0, "Gagal mengunggah.")).bisaUlang, true);
  assert.equal(gagalUpload(new ApiError(503, "Server sibuk.")).bisaUlang, true);
  const penuh = gagalUpload(new ApiError(429, "Kirim pesannya atau hapus sebagian lampiran dulu."));
  assert.equal(penuh.bisaUlang, true);
  assert.ok(!penuh.error.includes("Kirim pesannya"));
  assert.deepEqual(gagalUpload(new ApiError(400, "Isi file ini bukan teks.")), {
    error: "Isi file ini bukan teks.",
    bisaUlang: false,
  });
  assert.equal(gagalUpload(new ApiError(413, "File terlalu besar.")).bisaUlang, false);
});

test("batal sebelum tersimpan membuang lampirannya, gagal simpan juga", async () => {
  const { q, jobs, saved, dibuang } = setup(async (id) => {
    if (id === "gagal") throw new ApiError(400, "File tidak ditemukan atau sudah tersimpan.");
  });
  q.tambah(files(2));
  const [pertama, kedua] = q.daftar();
  q.tutup(kedua.key);
  assert.ok(jobs[1].aborted && !jobs[0].aborted);
  jobs[0].resolve("gagal");
  await tick();
  assert.deepEqual(saved, []);
  assert.deepEqual(dibuang, ["gagal"]);
  assert.deepEqual(
    q.daftar().map((u) => [u.key, u.status, u.bisaUlang]),
    [[pertama.key, "gagal", false]],
  );
  // Selesai terkirim setelah dibatalkan: tidak disimpan.
  q.tambah(files(1));
  const [baru] = q.daftar();
  jobs[2].sent = true;
  q.tutup(baru.key);
  jobs[2].resolve("telat");
  await tick();
  assert.deepEqual(dibuang, ["gagal", "telat"]);
  assert.deepEqual(saved, []);
});

test("batal saat sedang disimpan menghapus filenya dari File Saya", async () => {
  let lanjut!: () => void;
  const { q, jobs, saved, dihapus } = setup(() => new Promise<void>((r) => { lanjut = r; }));
  let reloads = 0;
  q.onSaved(() => reloads++);
  q.tambah(files(1));
  const [u] = q.daftar();
  jobs[0].sent = true;
  jobs[0].resolve("disimpan");
  await tick();
  q.tutup(u.key);
  lanjut();
  await tick();
  assert.deepEqual(saved, ["disimpan"]);
  assert.deepEqual(dihapus, ["disimpan"]);
  assert.equal(reloads, 0);
  assert.deepEqual(q.daftar(), []);
});

test("hentikan membatalkan semua upload dan tidak menyimpan yang telat selesai", async () => {
  const { q, jobs, saved, dibuang } = setup();
  q.tambah(files(BERSAMAAN + 2));
  jobs[0].sent = true;
  q.hentikan();
  assert.deepEqual(q.daftar(), []);
  assert.ok(jobs.slice(1).every((job) => job.aborted));
  jobs[0].resolve("telat");
  await tick();
  assert.deepEqual(saved, []);
  assert.deepEqual(dibuang, ["telat"]);
  // Antrean yang tersisa tidak ikut berjalan.
  assert.equal(jobs.length, BERSAMAAN);
});
