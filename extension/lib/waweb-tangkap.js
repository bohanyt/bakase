// Penangkap file dokumen WhatsApp Web untuk tarik WhatsApp (Laporan IT). Disuntikkan panel.js ke
// dunia halaman (world MAIN): WhatsApp menyerahkan file lewat URL.createObjectURL lalu
// <a download>.click() di halamannya sendiri, dan pembaca di waweb.js (dunia terisolasi) tidak
// bisa melihat panggilan itu.
//
// Penyadap hanya terpasang selama satu file diambil (event `app-tangkap-pasang` sampai
// `app-tangkap-lepas`, paling lama 90 detik), lalu fungsi asli dikembalikan. Unduhan browser
// dibatalkan, jadi tidak ada file di folder Downloads dan tidak ada dialog Open/Save. Alamat
// blob-nya dititipkan ke lapisan Bakase (`data-berkas-url`, dengan nama file dari atribut
// download di `data-berkas-nama`) untuk dibaca waweb.js, dan baru dicabut setelah penyadap
// dilepas. Unduhan yang tidak bisa dititipkan (lapisan tidak ada, atau sudah ada file yang
// dititipkan) diteruskan seperti biasa.
(() => {
  const VERSI = 2;
  const lama = window.__appTangkap;
  if (lama?.versi === VERSI) return;
  // Versi lain dari extension yang diperbarui tanpa memuat ulang tab: lepas dan buang dulu.
  try {
    lama?.buang?.();
  } catch {
    // Penangkap lama rusak: tetap pasang yang baru.
  }

  const BATAS_MS = 90_000;
  /** Penyadap yang sedang terpasang: fungsi asli, pengganti, batas waktu, dan blob yang ditahan. */
  let aktif = null;

  function sasaran(el) {
    return !!aktif && el instanceof HTMLAnchorElement && el.href.startsWith("blob:") && el.hasAttribute("download");
  }

  /** Titipkan alamat blob ke lapisan Bakase. False kalau tidak bisa, supaya unduhannya diteruskan. */
  function titip(a) {
    const lapisan = document.getElementById("app-wa-lapisan");
    if (!lapisan || lapisan.dataset.berkasUrl) return false;
    aktif.tertahan.add(a.href);
    // Nama dulu, supaya sudah ada begitu waweb.js melihat alamatnya.
    lapisan.dataset.berkasNama = String(a.getAttribute("download") ?? "").slice(0, 300);
    lapisan.dataset.berkasUrl = a.href;
    return true;
  }

  function pasang() {
    if (aktif) return;
    // Fungsi asli diambil saat dipasang, bukan saat skrip dimuat, supaya pengganti dari pihak
    // lain yang terpasang di antaranya tidak tertimpa.
    const asli = {
      klik: HTMLAnchorElement.prototype.click,
      kirim: EventTarget.prototype.dispatchEvent,
      cabut: URL.revokeObjectURL,
    };
    const ganti = {
      klik: function (...arg) {
        if (sasaran(this) && titip(this)) return undefined;
        return asli.klik.apply(this, arg);
      },
      kirim: function (e, ...arg) {
        if (e?.type === "click" && sasaran(this) && titip(this)) return false;
        return asli.kirim.call(this, e, ...arg);
      },
      cabut: function (url, ...arg) {
        // Blob yang dititipkan baru dicabut saat lepas, setelah waweb.js membacanya.
        if (aktif?.tertahan.has(String(url))) return undefined;
        return asli.cabut.call(this, url, ...arg);
      },
    };
    aktif = { asli, ganti, tertahan: new Set(), timer: setTimeout(lepas, BATAS_MS) };
    HTMLAnchorElement.prototype.click = ganti.klik;
    EventTarget.prototype.dispatchEvent = ganti.kirim;
    URL.revokeObjectURL = ganti.cabut;
  }

  /** Kembalikan fungsi asli, hanya yang masih berisi pengganti kita. Kalau pihak lain sudah
   * menggantinya lagi, pengganti kita tetap di rantainya tapi meneruskan semuanya. */
  function lepas() {
    if (!aktif) return;
    const { asli, ganti, tertahan, timer } = aktif;
    aktif = null;
    clearTimeout(timer);
    if (HTMLAnchorElement.prototype.click === ganti.klik) HTMLAnchorElement.prototype.click = asli.klik;
    if (EventTarget.prototype.dispatchEvent === ganti.kirim) EventTarget.prototype.dispatchEvent = asli.kirim;
    if (URL.revokeObjectURL === ganti.cabut) URL.revokeObjectURL = asli.cabut;
    for (const url of tertahan) asli.cabut.call(URL, url);
  }

  function buang() {
    lepas();
    document.removeEventListener("app-tangkap-pasang", pasang);
    document.removeEventListener("app-tangkap-lepas", lepas);
  }

  document.addEventListener("app-tangkap-pasang", pasang);
  document.addEventListener("app-tangkap-lepas", lepas);
  Object.defineProperty(window, "__appTangkap", {
    value: Object.freeze({ versi: VERSI, buang }),
    configurable: true,
  });
})();
