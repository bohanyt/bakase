// Panel samping: menampilkan Bakase di iframe dan menjembatani aksi di tab aktif.
// Hanya pesan dari iframe Bakase (origin HUB) yang dilayani, dan balasan hanya dikirim ke
// origin itu. Halaman dibaca oleh lib/snapshot.js (dibundel dari src/snapshot.js).

// Set this to the origin of your server, without a trailing slash.
const HUB = "http://127.0.0.1:8100";
// Batas teks gabungan semua frame. Teks yang lebih panjang tetap bisa dibaca Bakase lewat
// read_attachment, tapi halaman sepanjang ini biasanya sudah tidak relevan.
const MAX_TEXT = 100000;
const MAX_ACTION_TEXT = 24000;
/** Sama dengan batas lampiran Office di server. */
const MAX_FILE = 25 * 1024 * 1024;
/** Fokus user hanya pelengkap: frame Excel Online yang lambat tidak boleh menahan Baca halaman. */
const FOCUS_MS = 3000;
/** Unduhan Excel dibatalkan kalau tidak ada data masuk selama ini (byte pertama boleh dua kali
 * lebih lama, karena shared storage menyiapkan file dulu), lalu halaman dibaca dari layar. */
const STALL_MS = 30000;
/** Batas total satu unduhan Excel, supaya unduhan yang menetes sangat pelan tidak menahan panel. */
const DOWNLOAD_MS = 5 * 60 * 1000;
/** Kabar progres unduhan dikirim setiap kelipatan ini, atau paling jarang tiap PROGRESS_MS. */
const PROGRESS_STEP = 512 * 1024;
const PROGRESS_MS = 5000;
/** Batas tiap pemanggilan ke frame saat membaca layar. Frame yang tidak pernah selesai dimuat tidak
 * boleh membuat panel tertahan di status "sedang membaca". */
const PROBE_MS = 5000;
const FRAME_READ_MS = 15000;

/** `promise`, atau gagal (atau `fallback` kalau diberikan) setelah `ms`. Timernya selalu dibersihkan. */
function within(promise, ms, ...fallback) {
  let timer;
  const late = new Promise((resolve, reject) => {
    timer = setTimeout(() => (fallback.length ? resolve(fallback[0]) : reject(new Error("waktu habis"))), ms);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}
const REF = /^(?:f([1-9][0-9]{0,9}))?e[1-9][0-9]{0,15}$/;
const frame = document.getElementById("app");
const offline = document.getElementById("offline");
const retry = document.getElementById("retry");

async function panelUrl() {
  const url = new URL("/?panel=1", HUB);
  try {
    const tab = await activeTab();
    const active = tab?.url && new URL(tab.url);
    if (active?.origin === HUB && active.pathname === "/" && active.searchParams.get("microsoft") === "pilot") {
      url.searchParams.set("microsoft", "pilot");
    }
  } catch {
    // Edge bisa gagal mengembalikan tab saat panel baru dibuka.
  }
  url.searchParams.set("v", chrome.runtime.getManifest().version);
  return url.href;
}

const openingUrl = panelUrl();
let retryOnOnline = false;

async function healthy() {
  try {
    const response = await fetch(HUB + "/api/health", {
      cache: "no-store",
      signal: AbortSignal.timeout(6000),
    });
    return response.ok;
  } catch {
    return false;
  }
}

function showOffline() {
  frame.hidden = true;
  offline.hidden = false;
  retry.disabled = false;
  const retryPending = retryOnOnline;
  retryOnOnline = false;
  if (retryPending) return connect();
}

async function verifyFirstLoad() {
  // Edge juga memicu load untuk halaman gagal.
  retry.disabled = true;
  if (!await healthy()) {
    frame.removeAttribute("src");
    return showOffline();
  }
  retry.disabled = false;
  retryOnOnline = false;
}

async function connect() {
  if (frame.hasAttribute("src") || retry.disabled) return;
  retry.disabled = true;
  if (!await healthy()) return showOffline();
  const url = await openingUrl;
  frame.addEventListener("load", verifyFirstLoad, { once: true });
  frame.src = url;
  frame.hidden = false;
  offline.hidden = true;
  retry.disabled = false;
}

retry.addEventListener("click", connect);
window.addEventListener("online", () => {
  if (retry.disabled) retryOnOnline = true;
  else return connect();
});
document.addEventListener("DOMContentLoaded", connect, { once: true });

async function activeTab() {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  return tab;
}

/** Business Central online. BC on-premise dikenali dari parameter `company` di alamatnya, atau dari
 * nama instance web client bawaan di awal path (`/BC/`, `/BC250/`) saat company bawaan dipakai. */
const BC_HOST = /(^|\.)businesscentral\.dynamics\.com$/i;
const BC_INSTANCE = /^\/bc[0-9]*(\/|$)/i;
const MAX_BC_PAGE = 2000000000;

/** Nomor page Business Central dari parameter `page=` di alamat tab, atau null kalau tab itu
 * bukan BC. Situs lain juga memakai `page=` untuk nomor halaman daftar, jadi alamatnya
 * harus BC online atau BC on-premise (memuat `company`, atau path instance `/BC…/`). */
function bcPage(address) {
  let url;
  try {
    url = new URL(address);
  } catch {
    return null;
  }
  if (!/^https?:$/.test(url.protocol)) return null;
  const page = url.searchParams.get("page") || "";
  if (!/^[1-9][0-9]{0,9}$/.test(page) || Number(page) > MAX_BC_PAGE) return null;
  const bc = BC_HOST.test(url.hostname) || url.searchParams.has("company") || BC_INSTANCE.test(url.pathname);
  return bc ? Number(page) : null;
}

/** Bakase menanyakan page BC tab aktif setiap kali pesan dikirim. Hanya nomornya yang dibalas;
 * alamat, judul, dan isi tab tidak. */
async function answerBcPage(msg) {
  let page = null;
  try {
    const tab = await activeTab();
    page = tab?.url ? bcPage(tab.url) : null;
  } catch {
    // Edge bisa gagal mengembalikan tab; pesan tetap dikirim tanpa page.
  }
  frame.contentWindow.postMessage({ type: "app:page-bc-hasil", id: msg.id, page }, HUB);
}

function displayUrl(url) {
  const address = new URL(url);
  return /^https?:$/.test(address.protocol) ? address.origin + address.pathname : "";
}

/** Mencatat setiap perpindahan tab di jendela itu dan setiap navigasi tab yang dibaca, sejak
 * halaman mulai dibaca. Pengecekan sesaat saja tidak cukup: user bisa pindah ke tab lain dan
 * kembali di antara dua pengecekan, sementara captureVisibleTab memotret tab apa pun yang
 * sedang tampil. */
function watchTab(tab, onMove) {
  let moved = false;
  const changed = () => {
    if (moved) return;
    moved = true;
    onMove();
  };
  const onActivated = (info) => {
    if (info.windowId === tab.windowId) changed();
  };
  const onUpdated = (tabId, change) => {
    if (tabId === tab.id && (change.url || change.status === "loading")) changed();
  };
  const onGone = (tabId) => {
    if (tabId === tab.id) changed();
  };
  const onReplaced = (_, removedTabId) => onGone(removedTabId);
  chrome.tabs.onActivated.addListener(onActivated);
  chrome.tabs.onUpdated.addListener(onUpdated);
  chrome.tabs.onRemoved.addListener(onGone);
  chrome.tabs.onReplaced.addListener(onReplaced);
  return {
    moved: () => moved,
    stop() {
      chrome.tabs.onActivated.removeListener(onActivated);
      chrome.tabs.onUpdated.removeListener(onUpdated);
      chrome.tabs.onRemoved.removeListener(onGone);
      chrome.tabs.onReplaced.removeListener(onReplaced);
    },
  };
}

/** Tab yang dibaca masih tab yang tampil di jendelanya, dengan dokumen yang sama. */
async function stillShowing(tab, documentId, url) {
  if (!documentId) return false;
  const [active] = await chrome.tabs.query({ active: true, windowId: tab.windowId });
  if (active?.id !== tab.id) return false;
  // Frame utama yang macet dianggap bukan halaman yang sama, supaya panel tidak tertahan.
  const [probe] = await within(
    chrome.scripting.executeScript({ target: { tabId: tab.id, frameIds: [0] }, func: () => location.href }),
    PROBE_MS, []);
  return probe?.documentId === documentId && probe.result === url;
}

/** Screenshot hanya dipakai kalau sejak halaman mulai dibaca sampai sesudah dipotret tidak ada
 * perpindahan tab atau navigasi, dan tab serta dokumennya masih sama. Kalau ragu, dibuang:
 * teksnya tetap dikirim. */
async function captureSameTab(tab, { documentId, result }, watch) {
  if (watch.moved() || !(await stillShowing(tab, documentId, result.url))) return null;
  const image = await chrome.tabs.captureVisibleTab(tab.windowId, { format: "jpeg", quality: 70 });
  // Event perpindahan tab yang terjadi tepat saat memotret diberi waktu untuk sampai, lalu
  // dicek paling akhir (event juga bisa datang selagi pengecekan tab berjalan).
  await new Promise((r) => setTimeout(r, 200));
  const same = await stillShowing(tab, documentId, result.url);
  return same && !watch.moved() ? image : null;
}

const MERGE_NOTE = "\n\n[Terpotong: bagian halaman lain melewati batas baca.]";

/** Teks frame utama, lalu frame lain yang berisi (misalnya isi aplikasi bisnis yang ada
 * di iframe), paling banyak MAX_TEXT karakter termasuk catatannya, dipotong di akhir baris. */
function mergeFrames(main, extra) {
  let text = main.text;
  const refs = new Set(main.refEnds.map(([id]) => id));
  const addRefs = (part, end) => {
    for (const [id, offset] of part.refEnds) if (offset <= end) refs.add(id);
  };
  for (let i = 0; i < extra.length; i++) {
    const header = `\n\n## Bagian halaman: ${extra[i].title}\n`;
    const part = header + extra[i].text;
    const last = i === extra.length - 1;
    if (text.length + part.length + (last ? 0 : MERGE_NOTE.length) <= MAX_TEXT) {
      text += part;
      addRefs(extra[i], extra[i].text.length);
      continue;
    }
    const room = MAX_TEXT - text.length - MERGE_NOTE.length;
    if (room > 2000) {
      // Potong di akhir baris, kecuali barisnya sangat panjang (misalnya teks tanpa baris baru).
      const end = part.lastIndexOf("\n", room);
      const boundary = end > room / 2 ? end : room;
      text += part.slice(0, boundary);
      addRefs(extra[i], boundary - header.length);
    }
    text += MERGE_NOTE;
    break;
  }
  return { text, refs };
}

// Satu permintaan sekaligus. Watch terakhir dipertahankan sampai snapshot diganti.
let current = null;
let latest = null;
// Unduhan Excel yang sedang berjalan: kabar progresnya dari tab diteruskan ke Bakase.
let downloading = null;
let nextBase = 0;
/** Penanda panel ini, supaya urutan pembacaan hanya dibandingkan dengan pembacaan dari panel yang sama. */
const READ_EPOCH = crypto.randomUUID();
function refBase() {
  const base = nextBase;
  nextBase += 1000000;
  return base;
}

function unwatchSource(page) {
  if (!page.source) return;
  void chrome.scripting.executeScript({
    target: { tabId: page.tab.id, documentIds: [page.source.documentId] },
    func: (pageId) => globalThis.AppSnapshot?.unwatchFrame?.(pageId),
    args: [page.id],
  }).catch(() => {});
}

function forgetPage(page = latest) {
  if (!page || page !== latest) return;
  latest = null;
  page.watch.stop();
  unwatchSource(page);
  frame.contentWindow.postMessage({ type: "app:halaman-berubah", pageId: page.id }, HUB);
}
const sendProgress = (id, text, details) =>
  frame.contentWindow.postMessage({ type: "app:progres", id, text, ...details }, HUB);

async function readFrame(tabId, { frameId, documentId, url }, base, pageId = null) {
  const [r] = await chrome.scripting.executeScript({
    target: { tabId, documentIds: [documentId] },
    func: (prefix, start, expectedUrl, sourcePageId, epoch) => {
      if (location.href !== expectedUrl) return null;
      // Pembacaan lama yang baru jalan setelah pembacaan yang lebih baru (frame yang sempat macet
      // lalu ditinggal) tidak boleh menimpa ref halaman.
      const last = globalThis.__appRead;
      if (last?.epoch === epoch && last.base > start) return null;
      globalThis.__appRead = { epoch, base: start };
      if (sourcePageId) globalThis.AppSnapshot.watchFrame(sourcePageId, expectedUrl);
      return globalThis.AppSnapshot.readPage(prefix, start, !!sourcePageId);
    },
    args: [frameId === 0 ? "" : `f${frameId}`, base, url, pageId, READ_EPOCH],
  });
  return { frameId, documentId: r?.documentId, result: r?.result };
}

/** Menjalankan pembaca di semua frame tab. Frame yang tidak bisa dibaca (misalnya penampil PDF)
 * membuat seluruh pemanggilan gagal, jadi kalau begitu cukup frame utama. */
async function snapshot(tab, watch) {
  const tabId = tab.id;
  const probe = (target) => chrome.scripting.executeScript({ target, func: () => location.href });
  const inspected = await within(probe({ tabId, allFrames: true }), PROBE_MS).catch(() => []);
  if (!inspected.some((r) => r.frameId === 0)) inspected.unshift(...await within(probe({ tabId, frameIds: [0] }), PROBE_MS));
  const frames = inspected.filter((r) => r.documentId && typeof r.result === "string")
    .map(({ frameId, documentId, result }) => ({ frameId, documentId, url: result }));
  const top = frames.find((r) => r.frameId === 0);
  if (!top || top.url !== tab.url || watch.moved()) return [];

  const inject = (documentIds) => chrome.scripting.executeScript({
    target: { tabId, documentIds }, files: ["lib/snapshot.js"],
  });
  const installed = await within(inject(frames.map((f) => f.documentId)), PROBE_MS)
    .catch(() => within(inject([top.documentId]), PROBE_MS));
  const ready = new Set(installed.map((f) => f.documentId));
  const base = refBase();
  const settled = await Promise.allSettled(frames.filter((f) => ready.has(f.documentId))
    .map((f) => within(readFrame(tabId, f, base), FRAME_READ_MS)));
  return settled.flatMap((s) => (s.status === "fulfilled" && s.value.result ? [s.value] : []));
}

/** Fokus user dari semua frame jadi satu catatan pendek. Sheet dan sel didahulukan. */
const MAX_FOCUS = 500;
function mergeFocus(lists) {
  const items = [...new Set(lists.flatMap((list) => (Array.isArray(list) ? list : []))
    .filter((item) => typeof item === "string" && item.trim()))];
  items.sort((a, b) => Number(/^(sheet|sel) /.test(b)) - Number(/^(sheet|sel) /.test(a)));
  let text = "";
  for (const item of items.slice(0, 6)) {
    const next = text ? `${text}; ${item}` : item;
    if (next.length > MAX_FOCUS) break;
    text = next;
  }
  return text;
}

/** Fokus user di tab tanpa membaca seluruh halaman (dipakai saat file Excel Online diunduh).
 * Frame yang tidak bisa disuntik (misalnya penampil PDF) membuat pemanggilan semua frame gagal,
 * jadi kalau begitu cukup frame utama. */
async function readFocusOf(tab) {
  const run = async (target) => {
    await chrome.scripting.executeScript({ target, files: ["lib/snapshot.js"] });
    return chrome.scripting.executeScript({ target, func: () => globalThis.AppSnapshot?.readFocus?.() ?? [] });
  };
  // Injeksi ke semua frame menunggu tiap frame selesai dimuat; frame yang tidak pernah selesai
  // tidak boleh menahan unduhan file. Setelah waktunya habis, frame utama tidak dicoba lagi.
  let expired = false;
  const reading = run({ tabId: tab.id, allFrames: true })
    .catch(() => (expired ? [] : run({ tabId: tab.id, frameIds: [0] })))
    .catch(() => []);
  const results = await within(reading, FOCUS_MS, []).finally(() => {
    expired = true;
  });
  return mergeFocus(results.map((r) => r.result));
}

const megabytes = (bytes) =>
  (bytes / 1048576).toLocaleString("id-ID", { minimumFractionDigits: 1, maximumFractionDigits: 1 });

/** Teks progres unduhan, misalnya "Mengambil file Excel… 6,2 dari 13,8 MB". */
function downloadText(loaded, total) {
  // content-length bisa ukuran terkompresi, jadi total yang terlampaui tidak disebut.
  return total > 0 && loaded <= total
    ? `Mengambil file Excel… ${megabytes(loaded)} dari ${megabytes(total)} MB`
    : `Mengambil file Excel… ${megabytes(loaded)} MB`;
}

// excel-online:mulai
/** shared storage dan shared storage milik tenant kantor saja (`appid` dan `appid-my`). */
const OFFICE_STORAGE = /^appid(-my)?\.example\.com$/i;
/** Alamat unduh file Excel yang sedang dibuka di Excel Online (shared storage atau shared storage kantor).
 * Excel Online menggambar ulang selnya terus-menerus dan hanya merender yang tampil, jadi isi
 * lengkapnya diambil dari file aslinya, bukan dari layar. */
function excelDownloads(address) {
  let url;
  try {
    url = new URL(address);
  } catch {
    return [];
  }
  if (url.protocol !== "https:" || !OFFICE_STORAGE.test(url.hostname)) return [];
  const found = [];
  // Tautan berbagi: /:x:/g/... atau /:x:/r/...
  if (/^\/:x:\//i.test(url.pathname)) {
    const link = new URL(url.href);
    link.hash = "";
    link.searchParams.set("download", "1");
    found.push(link.href);
  }
  // File yang dibuka dari pustaka dokumen: .../_layouts/15/Doc.aspx?sourcedoc={GUID}
  const id = (url.searchParams.get("sourcedoc") || "").replace(/[{}]/g, "");
  const at = url.pathname.toLowerCase().indexOf("/_layouts/");
  if (at >= 0 && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id)) {
    found.push(`${url.origin}${url.pathname.slice(0, at)}/_layouts/15/download.aspx?UniqueId=${id}`);
  }
  return found;
}
// excel-online:akhir

/** Mengunduh file Excel dari tab itu sendiri, jadi memakai login user di browser (tanpa Microsoft
 * Graph). Hasilnya harus ZIP (xlsx/xlsm); halaman login atau error dilewati. */
async function fetchExcel(tab, addresses, token) {
  const [r] = await chrome.scripting.executeScript({
    target: { tabId: tab.id, frameIds: [0] },
    func: async (candidates, max, progressToken, stallMs, step, everyMs, totalMs) => {
      // Progres dikirim ke panel lewat runtime message; gagal kirim tidak menghentikan unduhan.
      const report = (loaded, total) => {
        try {
          chrome.runtime.sendMessage({ type: "app:unduh-excel", token: progressToken, loaded, total })?.catch?.(() => {});
        } catch {
          // Panel sudah ditutup.
        }
      };
      for (const address of candidates) {
        // Unduhan yang berhenti tanpa data (shared storage menggantung) dibatalkan supaya tidak menahan
        // Baca halaman sampai batas waktunya habis.
        // Byte pertama boleh ditunggu dua kali lebih lama (shared storage menyiapkan file dulu); setelah
        // data mulai masuk, setiap jeda tanpa data paling lama stallMs.
        const controller = new AbortController();
        const abort = () => controller.abort();
        let stall = setTimeout(abort, stallMs * 2);
        const ceiling = setTimeout(abort, totalMs);
        const alive = () => {
          clearTimeout(stall);
          stall = setTimeout(abort, stallMs);
        };
        try {
          const response = await fetch(address, { credentials: "include", signal: controller.signal });
          if (!response.ok) continue;
          const total = Number(response.headers.get("content-length") || 0);
          if (total > max) return { error: "too_big" };
          report(0, total);
          // Ukuran bisa tidak dikirim server, jadi batasnya ditegakkan sambil membaca.
          const reader = response.body.getReader();
          const parts = [];
          let size = 0;
          let reported = 0;
          let reportedAt = Date.now();
          for (;;) {
            const { done, value } = await reader.read();
            if (done) break;
            if (!value?.length) continue;
            alive();
            size += value.length;
            if (size > max) {
              await reader.cancel();
              return { error: "too_big" };
            }
            parts.push(value);
            if (size - reported >= step || Date.now() - reportedAt >= everyMs) {
              reported = size;
              reportedAt = Date.now();
              report(size, total);
            }
          }
          const bytes = new Uint8Array(size);
          let at = 0;
          for (const part of parts) {
            bytes.set(part, at);
            at += part.length;
          }
          if (bytes[0] !== 0x50 || bytes[1] !== 0x4b) continue;
          const disposition = response.headers.get("content-disposition") || "";
          const star = /filename\*=UTF-8''([^;]+)/i.exec(disposition);
          const plain = /filename="?([^";]+)"?/i.exec(disposition);
          let name = "";
          try {
            name = star ? decodeURIComponent(star[1]) : plain ? plain[1] : "";
          } catch {
            name = "";
          }
          let binary = "";
          for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
          return { name, data: btoa(binary) };
        } catch {
          // Coba alamat berikutnya (termasuk unduhan yang dibatalkan karena macet).
        } finally {
          clearTimeout(stall);
          clearTimeout(ceiling);
          // Badan respons yang tidak dibaca habis (misalnya balasan bukan 200) ikut dihentikan.
          abort();
        }
      }
      return null;
    },
    args: [addresses, MAX_FILE, token, STALL_MS, PROGRESS_STEP, PROGRESS_MS, DOWNLOAD_MS],
  });
  return r?.result ?? null;
}

function excelName(name, title) {
  // Karakter kontrol memang dibuang dari nama file.
  // eslint-disable-next-line no-control-regex
  const clean = (value) => String(value || "").replace(/[\u0000-\u001f\\/:*?"<>|]+/g, " ").replace(/\s+/g, " ").trim();
  let base = clean(name) || clean(title).replace(/\s*[-–|]\s*(Microsoft\s+)?Excel.*$/i, "") || "File Excel";
  base = base.replace(/\.xls$/i, ".xlsx");
  if (!/\.(xlsx|xlsm)$/i.test(base)) base += ".xlsx";
  return base.slice(-120);
}

async function readPage(msg) {
  const reply = (data) => frame.contentWindow.postMessage({ type: "app:halaman", id: msg.id, ...data }, HUB);
  // Satu pembacaan sekaligus (misalnya permintaan lama dari percakapan yang sudah ditinggal
  // masih berjalan).
  if (current) {
    reply({ error: "Halaman masih dibaca untuk permintaan sebelumnya. Coba lagi sebentar lagi." });
    return;
  }
  current = { id: msg.id };
  forgetPage();
  let watch = null;
  try {
    const tab = await activeTab();
    if (!tab?.id || !/^https?:/.test(tab.url || "")) {
      reply({ error: "Halaman ini tidak bisa dibaca. Buka halaman web (http/https) di tab aktif." });
      return;
    }
    const downloads = excelDownloads(tab.url);
    if (downloads.length) {
      sendProgress(msg.id, "Mencatat sheet yang kamu buka…");
      const focus = await readFocusOf(tab).catch(() => "");
      sendProgress(msg.id, "Mengambil file Excel…");
      downloading = { id: msg.id, tabId: tab.id, token: crypto.randomUUID() };
      const file = await fetchExcel(tab, downloads, downloading.token)
        .catch(() => null)
        .finally(() => {
          downloading = null;
        });
      if (file?.error === "too_big") {
        reply({ error: "File Excel ini lebih dari 25 MB. Unduh lalu lampirkan bagian yang dibutuhkan saja." });
        return;
      }
      if (file?.data) {
        const binary = atob(file.data);
        const bytes = new Uint8Array(binary.length);
        for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
        const page = { title: tab.title || "", url: displayUrl(tab.url), text: "", image: null, focus,
          file: { name: excelName(file.name, tab.title), bytes: bytes.buffer } };
        frame.contentWindow.postMessage({ type: "app:halaman", id: msg.id, page }, HUB, [bytes.buffer]);
        return;
      }
      // Tidak bisa diunduh (misalnya unduhan diblokir): baca layarnya seperti halaman biasa.
    }
    const readingWatch = watchTab(tab, () => {
      if (latest?.watch === readingWatch) forgetPage();
    });
    watch = readingWatch;
    sendProgress(msg.id, "Membaca struktur halaman…");
    const results = await snapshot(tab, watch);
    const top = results.find((r) => r.frameId === 0);
    if (!top?.result) throw new Error("isi halaman utama tidak terbaca");
    // Frame lain yang berisi (misalnya isi aplikasi di iframe), juga frame kecil yang memuat
    // pesan error.
    const extra = results
      .filter((r) => r.frameId !== 0 && typeof r.result?.text === "string")
      .filter((r) => r.result.text.length > 200 || r.result.stats?.messages > 0)
      .map((r) => r.result)
      .sort((a, b) => b.text.length - a.text.length);
    let image = null;
    try {
      sendProgress(msg.id, "Memotret layar…");
      image = await captureSameTab(tab, top, watch);
    } catch {
      // Screenshot tambahan saja; teks tetap dikirim.
    }
    const main = top.result;
    const { text, refs } = mergeFrames(main, extra);
    const focus = mergeFocus(results.map((r) => r.result?.focus));
    const pageData = { title: main.title, url: displayUrl(main.url), text, stats: main.stats, focus };
    const same = !watch.moved() && await stillShowing(tab, top.documentId, main.url).catch(() => false);
    if (!same || watch.moved()) {
      reply({ page: { ...pageData, image: null } });
      return;
    }
    const documents = new Map(results.map(({ frameId, documentId, result }) => [frameId, { frameId, documentId, url: result.url }]));
    const snapshotId = crypto.randomUUID();
    latest = { id: snapshotId, tab, watch, documents, refs, source: null };
    watch = null;
    reply({ page: { ...pageData, image, snapshotId, ambilTabel: true } });
  } catch {
    reply({ error: "Halaman tidak bisa dibaca. Buka halaman web di tab aktif dan coba lagi." });
  } finally {
    watch?.stop();
    if (current?.id === msg.id) current = null;
  }
}

function actionSnapshot(result) {
  const header = `Alamat: ${displayUrl(result.url)}\nDibaca: ${new Date().toISOString()}\n\n`;
  const text = header + result.text;
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= MAX_ACTION_TEXT) return { text, refEnds: result.refEnds };
  const note = "\n[Terpotong: snapshot melewati batas baca.]";
  const head = new TextDecoder().decode(bytes.subarray(0, MAX_ACTION_TEXT - note.length - 3));
  const end = head.lastIndexOf("\n");
  if (end < 0) return { text: head + note, refEnds: [] };
  return { text: head.slice(0, end) + note, refEnds: result.refEnds.filter(([, offset]) => header.length + offset <= end) };
}

async function actOnPage(msg) {
  const receivedAt = performance.now();
  const reply = (result) => frame.contentWindow.postMessage({ type: "app:hasil-aksi", id: msg.id, ...result }, HUB);
  const page = latest;
  if (page?.watch.moved()) forgetPage(page);
  if (current || !page || page !== latest || msg.pageId !== page.id) {
    reply({ status: "unavailable" });
    return;
  }
  const { ref, action, direction, remaining_ms } = msg;
  const match = typeof ref === "string" && REF.exec(ref);
  const table = action === "ambil_tabel";
  const valid = action === "gulir"
    ? ((match || ref === null) && ["up", "down", "to"].includes(direction) && (direction !== "to" || match))
    : ((action === "sorot" || table) && match && direction === undefined);
  if (!valid || !Number.isFinite(remaining_ms) || remaining_ms < 0 || remaining_ms > (table ? 62000 : 8000)) {
    reply({ status: "failed" });
    forgetPage(page);
    return;
  }
  if (remaining_ms === 0) {
    reply({ status: "timeout" });
    forgetPage(page);
    return;
  }
  const dest = page.documents.get(Number(match?.[1] || 0));
  if (!dest || (ref && !page.refs.has(ref))) {
    reply({ status: "stale_ref" });
    return;
  }
  const localDeadline = receivedAt + remaining_ms;
  const request = { id: msg.id, pageId: page.id, dest, localDeadline, cancelled: false, table,
    phase: "app:izin-aksi", lastProgress: -Infinity };
  current = request;
  const active = async () => {
    if (request.cancelled || latest !== page || performance.now() >= localDeadline) return false;
    const top = page.documents.get(0);
    const same = await stillShowing(page.tab, top.documentId, top.url);
    return same && !request.cancelled && latest === page && performance.now() < localDeadline;
  };
  let keep = false;
  try {
    if (!await active()) {
      reply({ status: "unavailable" });
      return;
    }
    const remaining = Math.min(remaining_ms, localDeadline - performance.now());
    if (remaining <= 0) {
      reply({ status: "timeout" });
      return;
    }
    const [r] = await chrome.scripting.executeScript({
      target: { tabId: page.tab.id, documentIds: [dest.documentId] },
      func: (args) => globalThis.AppSnapshot?.act(args),
      args: [{ id: request.id, pageId: page.id, action, ref, direction, url: dest.url, remaining_ms: remaining }],
    });
    if (!await active()) {
      reply({ status: "unavailable" });
      return;
    }
    const result = r?.result;
    if (result?.status === "table" && table) {
      const [source] = await chrome.scripting.executeScript({
        target: { tabId: page.tab.id, documentIds: [dest.documentId] },
        func: () => location.href,
      });
      if (source?.result !== dest.url || !await active()) {
        reply({ status: "unavailable" });
        return;
      }
      keep = true;
      reply({ status: "table", table: result.table });
      return;
    }
    if (result?.status !== "scrolled") {
      keep = result?.status === "highlighted" || result?.status === "stale_ref";
      reply({ status: result?.status || "failed" });
      return;
    }
    // Beri grid waktu untuk merender baris yang baru masuk ke layar.
    await new Promise((resolve) => setTimeout(resolve, 250));
    if (!await active()) {
      reply({ status: "unavailable" });
      return;
    }
    if (page.source && page.source.documentId !== dest.documentId) unwatchSource(page);
    page.source = dest;
    const fresh = await readFrame(page.tab.id, dest, refBase(), page.id);
    const same = await active();
    if (!same || fresh.result?.url !== dest.url) {
      reply({ status: "unavailable" });
      return;
    }
    const { text, refEnds } = actionSnapshot(fresh.result);
    page.refs = new Set(refEnds.map(([id]) => id));
    keep = true;
    reply({ status: "scrolled", moved: result.moved, text });
  } catch {
    reply({ status: "unavailable" });
  } finally {
    if (!keep) {
      if (page === latest) forgetPage(page);
      else unwatchSource(page);
    }
    current = null;
  }
}

async function verifyPage(msg) {
  const page = latest;
  let valid = false;
  if (page?.id === msg.pageId && page.source) {
    const source = page.source;
    const top = page.documents.get(0);
    try {
      const [probe] = await chrome.scripting.executeScript({
        target: { tabId: page.tab.id, documentIds: [source.documentId] },
        func: () => location.href,
      });
      valid = probe?.result === source.url && await stillShowing(page.tab, top.documentId, top.url)
        && page === latest && source === page.source;
    } catch {
      // Dokumen bisa hilang saat diperiksa.
    }
    if (!valid) forgetPage(page);
  }
  frame.contentWindow.postMessage({ type: "app:verifikasi-hasil", id: msg.id, valid }, HUB);
}

// Progres unduhan Excel dari tab yang sedang dibaca.
chrome.runtime.onMessage.addListener((msg, sender) => {
  if (msg?.type !== "app:unduh-excel" || !downloading) return;
  if (msg.token !== downloading.token || sender.tab?.id !== downloading.tabId) return;
  const loaded = Number(msg.loaded);
  const total = Number(msg.total);
  if (!Number.isFinite(loaded) || loaded < 0 || !Number.isFinite(total) || total < 0) return;
  sendProgress(downloading.id, downloadText(loaded, total));
});

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  const page = latest;
  if (!page || msg?.pageId !== page.id || sender.tab?.id !== page.tab.id) return;
  if (msg.type === "app:frame-berubah" && (sender.documentId === page.source?.documentId ||
      (current?.table && sender.documentId === current.dest.documentId))) {
    forgetPage(page);
    return;
  }
  if (!current || msg.id !== current.id) return;
  const allowed = sender.documentId === current.dest.documentId && !current.cancelled && !page.watch.moved()
    && performance.now() < current.localDeadline;
  if (current.table && current.phase === null && msg.type === "app:lanjut-tabel") {
    const { rows } = msg;
    if (allowed && Number.isInteger(rows) && rows > 0 && rows <= 5000 &&
        performance.now() - current.lastProgress >= 400) {
      current.lastProgress = performance.now();
      sendProgress(current.id, `Mengambil tabel: ${rows} baris…`, { rows });
    }
    sendResponse(allowed);
  } else if (current.phase && msg.type === current.phase) {
    if (allowed) current.phase = msg.type === "app:izin-aksi" ? "app:cek-aksi" : null;
    sendResponse(allowed);
  }
});

// Tarik WhatsApp Web untuk Laporan IT. Pembaca ada di lib/waweb.js; alamat elemen dikirim
// hub bersama permintaan. Hanya tab web.whatsapp.com yang sedang aktif yang dibaca.
const WA = "https://web.whatsapp.com";
let tarikanWa = null;

async function tabWa() {
  const tab = await activeTab();
  let origin = "";
  try {
    origin = tab?.url ? new URL(tab.url).origin : "";
  } catch {
    origin = "";
  }
  if (origin !== WA) throw new Error("Buka tab web.whatsapp.com dulu, lalu jalankan dari panel Bakase di sampingnya.");
  return tab;
}

async function jalankanWa(tabId, fungsi, ...args) {
  const target = { tabId, frameIds: [0] };
  await chrome.scripting.executeScript({ target, files: ["lib/waweb.js"] });
  const [r] = await chrome.scripting.executeScript({
    target,
    func: (fungsi, args) => globalThis.appWa?.[fungsi]?.(...args) ?? { gagal: "pembaca", pesan: "Pembaca WhatsApp Web tidak termuat." },
    args: [fungsi, args],
  });
  return r?.result;
}

/** Penangkap file dokumen di dunia halaman WhatsApp Web (lihat lib/waweb-tangkap.js). */
async function pasangTangkapWa(tabId) {
  await chrome.scripting.executeScript({ target: { tabId, frameIds: [0] }, world: "MAIN", files: ["lib/waweb-tangkap.js"] });
}

const URUTAN_WA = ["day,month,year", "month,day,year", "year,month,day"];
function urutanWa(u) {
  return Array.isArray(u) && u.every((x) => typeof x === "string") && URUTAN_WA.includes(u.join()) ? u : null;
}

function keBuffer(base64) {
  const biner = atob(base64);
  const bytes = new Uint8Array(biner.length);
  for (let i = 0; i < biner.length; i += 1) bytes[i] = biner.charCodeAt(i);
  return bytes.buffer;
}

async function daftarWa(msg) {
  const balas = (data) => frame.contentWindow.postMessage({ type: "app:wa-daftar-hasil", id: msg.id, ...data }, HUB);
  try {
    const tab = await tabWa();
    const hasil = await jalankanWa(tab.id, "daftar", msg.konfigurasi, msg.dari);
    if (!hasil || hasil.gagal) balas({ error: hasil?.pesan ?? "Daftar chat tidak bisa dibaca.", kode: hasil?.gagal ?? "tidak-dikenal" });
    else balas({ chats: hasil.chats, urutan: urutanWa(hasil.urutan), ganda: Number(hasil.ganda) || 0 });
  } catch (e) {
    balas({ error: e instanceof Error ? e.message : "Daftar chat tidak bisa dibaca.", kode: "tab" });
  }
}

async function tarikWa(msg) {
  const kirim = (data, transfer = []) => frame.contentWindow.postMessage({ id: msg.id, ...data }, HUB, transfer);
  if (tarikanWa) return kirim({ type: "app:wa-gagal", error: "Masih ada tarikan WhatsApp yang berjalan.", kode: "sibuk" });
  const chats = Array.isArray(msg.chats) ? msg.chats.filter((c) => typeof c === "string").slice(0, 200) : [];
  const permintaan = { id: msg.id, tabId: null, batal: false };
  tarikanWa = permintaan;
  let tab;
  let memasang = false;
  const cekBatal = () => {
    if (permintaan.batal) throw new Error("Tarikan dibatalkan.");
  };
  const teks = (ke) => `Bakase sedang membaca ${ke} dari ${chats.length} chat. Jangan klik dulu sampai selesai.`;
  try {
    tab = await tabWa();
    cekBatal();
    memasang = true;
    await jalankanWa(tab.id, "pasangLapisan", teks(1));
    permintaan.tabId = tab.id;
    cekBatal();
    for (let i = 0; i < chats.length; i += 1) {
      const nama = chats[i];
      if (i > 0) {
        // Jeda acak 2-6 detik antar-chat, supaya ritmenya tidak seperti mesin.
        const henti = await jalankanWa(tab.id, "jeda", 2000 + Math.random() * 4000);
        cekBatal();
        if (!henti || henti.gagal) {
          kirim({ type: "app:wa-gagal", error: henti?.pesan ?? "Tarikan berhenti.", kode: henti?.gagal ?? "tidak-dikenal" });
          return;
        }
      }
      const progres = { type: "app:wa-progres", ke: i + 1, total: chats.length, nama };
      kirim(progres);
      await jalankanWa(tab.id, "ubahLapisan", teks(i + 1));
      cekBatal();
      await pasangTangkapWa(tab.id);
      cekBatal();
      // Membaca chat lalu mengambil dokumennya bisa lebih dari 6 menit; kabar tiap menit supaya hub
      // tidak menganggap extension putus.
      const denyut = setInterval(() => { if (!permintaan.batal) kirim(progres); }, 60_000);
      let hasil;
      try {
        hasil = await jalankanWa(tab.id, "tarik", msg.konfigurasi, nama, msg.dari, msg.sampai, urutanWa(msg.urutan));
      } finally {
        clearInterval(denyut);
      }
      cekBatal();
      if (!hasil || hasil.gagal) {
        kirim({ type: "app:wa-gagal", error: hasil?.pesan ?? "Chat tidak bisa dibaca.", kode: hasil?.gagal ?? "tidak-dikenal" });
        return;
      }
      const gambar = hasil.gambar.map((g) => ({ nama: g.nama, bytes: keBuffer(g.base64) }));
      const dokumen = (hasil.dokumen ?? []).map((d) => ({ nama: d.nama, bytes: keBuffer(d.base64) }));
      kirim(
        {
          type: "app:wa-chat",
          nama,
          pesan: hasil.pesan,
          gambar,
          dokumen,
          dokumenGagal: hasil.dokumenGagal ?? {},
          riwayatSejak: hasil.riwayatSejak,
          dibaca: hasil.dibaca,
        },
        [...gambar, ...dokumen].map((g) => g.bytes),
      );
    }
    kirim({ type: "app:wa-selesai" });
  } catch (e) {
    if (permintaan.batal) kirim({ type: "app:wa-gagal", error: "Tarikan dibatalkan.", kode: "batal" });
    else if (!tab) kirim({ type: "app:wa-gagal", error: e.message, kode: "tab" });
    else kirim({ type: "app:wa-gagal", error: "Tab WhatsApp Web tertutup atau berpindah halaman. Tidak ada yang dikirim dari chat yang belum selesai.", kode: "tab" });
  } finally {
    try {
      if (memasang) await jalankanWa(tab.id, "lepasLapisan");
    } catch {
      // Tab sudah tertutup.
    } finally {
      tarikanWa = null;
    }
  }
}

async function batalWa(msg) {
  if (!tarikanWa || tarikanWa.id !== msg.id || tarikanWa.batal) return;
  tarikanWa.batal = true;
  if (tarikanWa.tabId === null) return;
  try {
    await jalankanWa(tarikanWa.tabId, "batal");
  } catch {
    // Tab sudah tertutup; tarikan berhenti sendiri.
  }
}

window.addEventListener("message", (event) => {
  if (event.origin !== HUB || event.source !== frame.contentWindow) return;
  const msg = event.data;
  if (!msg) return;
  if (msg.type === "app:lepas-halaman" && msg.pageId === latest?.id) {
    forgetPage();
    return;
  }
  if (typeof msg.id !== "string") return;
  if (msg.type === "app:baca-halaman") void readPage(msg);
  else if (msg.type === "app:page-bc") void answerBcPage(msg);
  else if (msg.type === "app:wa-daftar") void daftarWa(msg);
  else if (msg.type === "app:wa-tarik") void tarikWa(msg);
  else if (msg.type === "app:wa-batal") void batalWa(msg);
  else if (msg.type === "app:aksi-halaman") void actOnPage(msg);
  else if (msg.type === "app:verifikasi-halaman") void verifyPage(msg);
  else if (msg.type === "app:batal-aksi" && current?.id === msg.id && current.pageId === msg.pageId) {
    current.cancelled = true;
    if (msg.pageId === latest?.id) forgetPage();
  }
});
