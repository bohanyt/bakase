//! Docs resmi Business Central dari repo GitHub MicrosoftDocs, lisensi CC BY 4.0.
//!
//! `docs-bc` mengambil Markdown-nya lewat clone dangkal dan sparse tanpa gambar, me-resolve
//! `[!INCLUDE]`, membuang sintaks khusus Learn, lalu menulis satu file per halaman dengan judul
//! halaman sebagai nama file. `.learn.tsv` di akar setiap folder keluaran memetakan file ke
//! halaman Learn (tautan sitasi, sekaligus atribusi CC BY) dan nomor page BC dari
//! `ms.search.form`. Isi clone diperlakukan sebagai data: tidak ada skrip dari sana yang
//! dijalankan, dan INCLUDE tidak boleh menunjuk ke luar folder clone.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use anyhow::{Context, Result};
use regex::{Captures, Regex};

/// Peta file ke halaman Learn di akar folder keluaran. Berawalan titik, jadi tidak ikut
/// terindeks.
pub const SIDECAR: &str = ".learn.tsv";
const SIDECAR_HEADER: &str = "# path\turl\tms.search.form\n";
const DEFAULT_FOLDER: &str = r"D:\App\docs-bc";
const LOG: &str = "docs-bc.log";
/// Ringkasan run terakhir untuk pemberitahuan pembaruan data. Di akar folder, bukan di folder
/// sumber, jadi tidak ikut terindeks.
const RESULT: &str = "docs-bc-hasil.json";
/// Contoh judul per jenis perubahan di `RESULT`.
const EXAMPLES: usize = 5;
const LEARN: &str = "https://learn.microsoft.com/";
const BRANCH: &str = "main";
/// Halaman terbesar sekarang sekitar 300 KB.
const MAX_PAGE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SIDECAR_BYTES: u64 = 16 * 1024 * 1024;
const MAX_INCLUDE_DEPTH: usize = 5;
/// Isi INCLUDE paling banyak per halaman. Halaman terbesar sekarang sekitar 300 KB, jadi batas
/// ini hanya menahan INCLUDE yang berulang atau bersarang tanpa ujung.
const MAX_INCLUDE_BYTES: usize = 2 * 1024 * 1024;
const MAX_TITLE_CHARS: usize = 120;

struct Repo {
    /// Nama folder keluaran, sama dengan nama sumber di config.
    source: &'static str,
    url: &'static str,
    clone: &'static str,
    docset: &'static str,
    learn: &'static str,
    /// Folder di akar docset yang tidak disalin.
    skip: &'static [&'static str],
}

const REPOS: [Repo; 2] = [
    Repo {
        source: "app-Docs",
        url: "https://github.com/MicrosoftDocs/dynamics365smb-docs",
        clone: "dynamics365smb-docs",
        docset: "business-central",
        learn: "https://learn.microsoft.com/en-us/dynamics365/business-central/",
        // Fitur lokal untuk negara tertentu; Indonesia tidak ada di sana.
        skip: &["LocalFunctionality"],
    },
    Repo {
        source: "app-Docs-Dev",
        url: "https://github.com/MicrosoftDocs/dynamics365smb-devitpro-pb",
        clone: "dynamics365smb-devitpro-pb",
        docset: "dev-itpro",
        learn: "https://learn.microsoft.com/en-us/dynamics365/business-central/dev-itpro/",
        skip: &[],
    },
];

const USAGE: &str = "Pemakaian: rag-hub-server docs-bc [--folder <folder>] [--ingest <config slot>] [--paksa] [--pasang-task]";

#[cfg(windows)]
const TASK: crate::vm::backup::ToolsTask = crate::vm::backup::ToolsTask {
    name: r"\Bakase Docs BC",
    label: "docs-bc",
    mutex: r"Global\BakaseDocsBcTask",
    schedule: "<ScheduleByWeek><DaysOfWeek><Sunday /></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>",
    at: "03:30:00",
    limit: "PT3H",
    principal: "DocsBc",
};

#[derive(Debug, PartialEq)]
struct Options {
    folder: PathBuf,
    ingest: Option<PathBuf>,
    install: bool,
    /// Tulis walau jumlah halaman turun di bawah separuh run sebelumnya.
    force: bool,
}

fn value<'a>(args: &mut impl Iterator<Item = &'a str>, name: &str) -> Result<&'a str> {
    args.next()
        .filter(|v| !v.is_empty() && !v.starts_with("--"))
        .with_context(|| format!("isi {name}. {USAGE}"))
}

fn parse(args: &[String]) -> Result<Options> {
    let mut options = Options {
        folder: DEFAULT_FOLDER.into(),
        ingest: None,
        install: false,
        force: false,
    };
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--folder" => options.folder = value(&mut args, "--folder")?.into(),
            "--ingest" => options.ingest = Some(value(&mut args, "--ingest")?.into()),
            "--pasang-task" => options.install = true,
            "--paksa" => options.force = true,
            _ => anyhow::bail!("opsi docs-bc tidak dikenal: {arg}. {USAGE}"),
        }
    }
    Ok(options)
}

pub fn cli(args: &[String]) -> Result<()> {
    let options = parse(args)?;
    let folder = std::path::absolute(&options.folder)?;
    let config = options.ingest.map(std::path::absolute).transpose()?;
    if options.install {
        let config = config.context("--pasang-task butuh --ingest <config slot>")?;
        anyhow::ensure!(!options.force, "--paksa tidak ikut task mingguan");
        return install_task(&folder, &config);
    }
    fs::create_dir_all(&folder)
        .with_context(|| format!("gagal membuat folder {}", folder.display()))?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(folder.join(".kunci"))?;
    lock.try_lock()
        .map_err(|_| anyhow::anyhow!("docs-bc lain sedang berjalan untuk folder ini"))?;
    let result = sync(&folder, options.force);
    let mut line = match &result {
        Ok(reports) => format!(
            "OK {}",
            reports
                .iter()
                .map(Report::summary)
                .collect::<Vec<_>>()
                .join(" | ")
        ),
        Err(e) => format!("GAGAL {e:#}"),
    };
    let ingested = match (&result, &config) {
        (Ok(_), Some(config)) => {
            // Ingest biasa untuk semua sumber, sama seperti dijalankan manual; prosesnya
            // terpisah supaya log dan penanganan paniknya sama dengan perintah `ingest`.
            let status = Command::new(std::env::current_exe()?)
                .arg("ingest")
                .arg(config)
                .stdin(Stdio::null())
                .status()
                .context("gagal menjalankan ingest")?;
            line.push_str(&format!(" | ingest {status}"));
            Some(status.success())
        }
        _ => None,
    };
    let now = now_text()?;
    append_log(&folder.join(LOG), &format!("{now} {line}"))?;
    write_result(&folder.join(RESULT), &now, &result, ingested)?;
    println!("{line}");
    result?;
    anyhow::ensure!(
        ingested != Some(false),
        "ingest gagal; lihat keluaran di atas"
    );
    Ok(())
}

/// Waktu sekarang (WIB) sebagai `YYYY-MM-DD HH:MM:SS`.
fn now_text() -> Result<String> {
    let now = time::OffsetDateTime::now_utc().to_offset(time::UtcOffset::from_hms(7, 0, 0)?);
    Ok(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    ))
}

fn append_log(path: &Path, line: &str) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{line}")?;
    Ok(())
}

/// Hasil satu docset dalam satu run.
struct Report {
    source: &'static str,
    commit: String,
    pages: usize,
    counts: Counts,
    written: Written,
}

impl Report {
    fn summary(&self) -> String {
        let Self {
            counts, written, ..
        } = self;
        let mut part = format!(
            "{} {}: {} halaman, {} include, {} include tidak ketemu, {} dilewati, {} baru, {} diubah, {} dihapus",
            self.source,
            self.commit,
            self.pages,
            counts.includes,
            counts.unresolved,
            counts.skipped,
            written.added.len(),
            written.changed.len(),
            written.removed.len()
        );
        if counts.capped > 0 {
            part.push_str(&format!(
                ", {} include melebihi batas per halaman",
                counts.capped
            ));
        }
        part
    }

    fn json(&self) -> serde_json::Value {
        // Nama file adalah judul halaman.
        let titles = |paths: &[String]| -> Vec<String> {
            paths
                .iter()
                .take(EXAMPLES)
                .map(|p| {
                    let name = p.rsplit('/').next().unwrap_or(p);
                    name.strip_suffix(".md").unwrap_or(name).to_string()
                })
                .collect()
        };
        let w = &self.written;
        serde_json::json!({
            "sumber": self.source,
            "commit": self.commit,
            "halaman": self.pages,
            "baru": w.added.len(),
            "diubah": w.changed.len(),
            "dihapus": w.removed.len(),
            "contoh_baru": titles(&w.added),
            "contoh_diubah": titles(&w.changed),
            "contoh_dihapus": titles(&w.removed),
        })
    }
}

/// Menulis ringkasan run ke `path` (ganti utuh): waktu, berhasil atau tidak, hasil per docset,
/// dan status ingest (`null` kalau ingest tidak diminta atau sinkronnya gagal).
fn write_result(
    path: &Path,
    now: &str,
    result: &Result<Vec<Report>>,
    ingested: Option<bool>,
) -> Result<()> {
    let value = match result {
        Ok(reports) => serde_json::json!({
            "waktu": now,
            "ok": true,
            "docset": reports.iter().map(Report::json).collect::<Vec<_>>(),
            "ingest_ok": ingested,
        }),
        Err(e) => serde_json::json!({
            "waktu": now,
            "ok": false,
            "galat": format!("{e:#}"),
            "docset": [],
            "ingest_ok": null,
        }),
    };
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_string_pretty(&value)?)?;
    fs::rename(&temp, path)?;
    Ok(())
}

fn sync(folder: &Path, force: bool) -> Result<Vec<Report>> {
    let mut docsets = Vec::new();
    for repo in &REPOS {
        let root = folder.join("git").join(repo.clone);
        let commit = fetch(&root, repo).with_context(|| format!("gagal mengambil {}", repo.url))?;
        let (pages, counts) = collect(&root, repo)?;
        docsets.push((repo, commit, pages, counts));
    }
    // Semua docset dicek sebelum ada yang ditulis, jadi run yang ditolak tidak mengubah apa pun.
    for (repo, _, pages, _) in &docsets {
        check_shrink(&folder.join(repo.source), repo.source, pages.len(), force)?;
    }
    let mut reports = Vec::new();
    for (repo, commit, pages, counts) in docsets {
        let written = write_output(&folder.join(repo.source), &pages)?;
        reports.push(Report {
            source: repo.source,
            commit,
            pages: pages.len(),
            counts,
            written,
        });
    }
    Ok(reports)
}

/// Jumlah baris halaman di `.learn.tsv` run sebelumnya; 0 kalau belum ada.
fn previous_pages(out: &Path) -> usize {
    fs::read_to_string(out.join(SIDECAR))
        .map(|text| {
            text.lines()
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .count()
        })
        .unwrap_or(0)
}

/// Menolak run yang akan menghapus lebih dari separuh halaman, misalnya karena struktur repo
/// berubah atau checkout tidak lengkap. `--paksa` melewati pemeriksaan ini.
fn check_shrink(out: &Path, source: &str, pages: usize, force: bool) -> Result<()> {
    let previous = previous_pages(out);
    anyhow::ensure!(
        force || pages * 2 >= previous,
        "{source}: hanya {pages} halaman, padahal run sebelumnya {previous} (di bawah separuh). \
         Tidak ada yang ditulis atau dihapus; periksa repo, lalu jalankan dengan --paksa kalau memang benar"
    );
    Ok(())
}

/// Mengambil commit terbaru docset `repo` ke folder `root` dan mengembalikan SHA pendeknya.
/// Ini satu-satunya bagian yang memakai Git, jadi bisa diganti unduhan arsip tanpa mengubah
/// pembersihan.
fn fetch(root: &Path, repo: &Repo) -> Result<String> {
    update_clone(root, repo)?;
    Ok(git(Some(root), &["rev-parse", "--short", "HEAD"])?
        .trim()
        .to_string())
}

fn git(dir: Option<&Path>, args: &[&str]) -> Result<String> {
    let mut command = Command::new("git");
    // Clone publik: tidak ada kredensial, prompt, atau helper yang boleh ikut.
    command.args([
        "-c",
        "core.longpaths=true",
        "-c",
        "core.autocrlf=false",
        "-c",
        "core.symlinks=false",
        "-c",
        "credential.helper=",
    ]);
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    let output = command
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::null())
        .output()
        .context("git tidak bisa dijalankan; pastikan Git terpasang dan ada di PATH")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr.lines().rev().find(|l| !l.trim().is_empty());
        anyhow::bail!(
            "git {} gagal ({}): {}",
            args[0],
            output.status,
            reason.unwrap_or("").trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn update_clone(clone: &Path, repo: &Repo) -> Result<()> {
    let pattern = format!("/{}/**/*.md", repo.docset);
    let target = if clone.join(".git").is_dir() {
        git(
            Some(clone),
            &["fetch", "--quiet", "--depth", "1", "origin", BRANCH],
        )?;
        "FETCH_HEAD"
    } else {
        if clone.exists() {
            // Sisa clone yang gagal di tengah jalan.
            fs::remove_dir_all(clone)?;
        }
        fs::create_dir_all(clone.parent().context("folder clone tidak valid")?)?;
        let path = clone.to_str().context("path clone harus UTF-8")?;
        git(
            None,
            &[
                "clone",
                "--quiet",
                "--depth",
                "1",
                "--filter=blob:none",
                "--no-checkout",
                "--single-branch",
                "--branch",
                BRANCH,
                repo.url,
                path,
            ],
        )?;
        "HEAD"
    };
    git(
        Some(clone),
        &["sparse-checkout", "set", "--no-cone", &pattern],
    )?;
    git(Some(clone), &["reset", "--quiet", "--hard", target])?;
    Ok(())
}

#[derive(Debug, Default, PartialEq)]
struct Counts {
    includes: usize,
    unresolved: usize,
    /// Halaman NOINDEX, terlalu besar, tidak terbaca, atau tanpa isi.
    skipped: usize,
    /// INCLUDE yang tidak diambil karena isi INCLUDE halamannya sudah mencapai batas.
    capped: usize,
}

#[derive(Debug, PartialEq)]
struct Page {
    /// Path keluaran relatif terhadap folder sumber, dengan `/`.
    path: String,
    url: String,
    forms: String,
    text: String,
}

/// Semua halaman docset `repo`, dibersihkan dan diberi nama file dari judulnya.
fn collect(clone: &Path, repo: &Repo) -> Result<(Vec<Page>, Counts)> {
    let docset = clone.join(repo.docset);
    let mut files = Vec::new();
    list_pages(&docset, "", repo.skip, &mut files)?;
    let mut by_name = HashMap::new();
    index_includes(&docset, repo.docset, false, &mut by_name)?;
    let mut includes = Includes {
        root: clone,
        docset: repo.docset,
        cache: HashMap::new(),
        by_name,
        resolved: 0,
        unresolved: 0,
        capped: 0,
        limit: MAX_INCLUDE_BYTES,
        budget: MAX_INCLUDE_BYTES,
    };
    let mut counts = Counts::default();
    let mut used = HashSet::new();
    let mut pages = Vec::new();
    for rel in files {
        let path = docset.join(&rel);
        let text = match fs::metadata(&path) {
            Ok(meta) if meta.len() <= MAX_PAGE_BYTES => fs::read(&path).ok(),
            _ => None,
        };
        let Some(text) = text else {
            counts.skipped += 1;
            continue;
        };
        let source = format!("{}/{rel}", repo.docset);
        let Some(page) = clean_page(&String::from_utf8_lossy(&text), &source, &mut includes) else {
            counts.skipped += 1;
            continue;
        };
        let slug = rel.rsplit('/').next().unwrap_or(&rel);
        let slug = slug.strip_suffix(".md").unwrap_or(slug);
        let dir = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
        let base = file_title(&page.title).unwrap_or_else(|| slug.to_string());
        let mut name = format!("{base}.md");
        let mut n = 1;
        while !used.insert(format!("{dir}/{name}").to_lowercase()) {
            // Nama file asli unik per folder, tapi judul halaman lain bisa sama dengan
            // "judul (nama file)".
            name = if n == 1 {
                format!("{base} ({slug}).md")
            } else {
                format!("{base} ({slug} {n}).md")
            };
            n += 1;
        }
        pages.push(Page {
            path: if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            },
            url: format!("{}{}", repo.learn, rel.strip_suffix(".md").unwrap_or(&rel)),
            forms: page.forms,
            text: page.text,
        });
    }
    counts.includes = includes.resolved;
    counts.unresolved = includes.unresolved;
    counts.capped = includes.capped;
    Ok((pages, counts))
}

/// Halaman `.md` yang diterbitkan Learn, urut nama: tanpa folder `includes`, `media`,
/// `breadcrumb`, daftar isi, dan README.
fn list_pages(dir: &Path, rel: &str, skip: &[&str], out: &mut Vec<String>) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let kind = entry.file_type()?;
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let lower = name.to_lowercase();
        if name.starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            let skipped = matches!(lower.as_str(), "includes" | "media" | "breadcrumb")
                || (rel.is_empty() && skip.contains(&name.as_str()));
            if !skipped {
                list_pages(&entry.path(), &path, skip, out)?;
            }
        } else if kind.is_file()
            && lower.ends_with(".md")
            && !matches!(lower.as_str(), "toc.md" | "readme.md")
        {
            out.push(path);
        }
    }
    Ok(())
}

/// File di folder `includes` mana pun, per nama file, untuk INCLUDE yang path-nya salah di
/// repo (Learn tetap menampilkannya dari folder lain). Yang pertama menurut urutan nama menang.
fn index_includes(
    dir: &Path,
    rel: &str,
    inside: bool,
    out: &mut HashMap<String, String>,
) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let kind = entry.file_type()?;
        let path = format!("{rel}/{name}");
        if kind.is_dir() {
            let includes = inside || name.eq_ignore_ascii_case("includes");
            index_includes(&entry.path(), &path, includes, out)?;
        } else if kind.is_file() && inside && name.to_lowercase().ends_with(".md") {
            out.entry(name.to_lowercase()).or_insert(path);
        }
    }
    Ok(())
}

struct Includes<'a> {
    root: &'a Path,
    docset: &'a str,
    /// Isi file include (tanpa front matter) per path relatif di clone.
    cache: HashMap<String, Option<String>>,
    by_name: HashMap<String, String>,
    resolved: usize,
    unresolved: usize,
    capped: usize,
    /// Isi INCLUDE paling banyak per halaman.
    limit: usize,
    /// Sisa anggaran halaman yang sedang dibersihkan.
    budget: usize,
}

/// INCLUDE yang isinya tidak diambil: banner pelatihan di kaki halaman dan daftar kontributor.
const DROPPED_INCLUDES: [&str; 2] = ["footer-banner.md", "contributor_credit.md"];

impl Includes<'_> {
    fn body(&mut self, rel: &str) -> Option<String> {
        if let Some(body) = self.cache.get(rel) {
            return body.clone();
        }
        let path = self.root.join(rel);
        let body = match fs::metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_PAGE_BYTES => {
                fs::read(&path).ok().map(|bytes| {
                    let text = normalize(&String::from_utf8_lossy(&bytes));
                    strip_comments(split_front_matter(&text).1)
                        .trim_end()
                        .to_string()
                })
            }
            _ => None,
        };
        self.cache.insert(rel.to_string(), body.clone());
        body
    }

    /// Isi INCLUDE `target` dari file di folder `dir`, beserta foldernya untuk INCLUDE di
    /// dalamnya.
    fn find(&mut self, dir: &str, target: &str) -> Option<(String, String)> {
        let exact = join_rel(dir, target, self.docset);
        let rel = exact
            .filter(|rel| self.root.join(rel).is_file())
            .or_else(|| {
                let name = target.rsplit(['/', '\\']).next()?.to_lowercase();
                self.by_name.get(&name).cloned()
            })?;
        let body = self.body(&rel)?;
        let folder = rel.rsplit_once('/').map_or("", |(d, _)| d).to_string();
        Some((body, folder))
    }

    /// INCLUDE di luar blok kode diganti isinya, berulang sampai `MAX_INCLUDE_DEPTH`.
    fn resolve(&mut self, text: &str, dir: &str, depth: usize) -> String {
        let mut fence = Fence::default();
        let mut out = Vec::new();
        for line in text.split('\n') {
            if fence.code(line) || !INCLUDE.is_match(line) {
                out.push(line.to_string());
                continue;
            }
            let mut result = String::new();
            let mut last = 0;
            for caps in INCLUDE.captures_iter(line) {
                let all = caps.get(0).expect("grup 0 selalu ada");
                result.push_str(&line[last..all.start()]);
                last = all.end();
                let target = &caps[1];
                let name = target.rsplit(['/', '\\']).next().unwrap_or(target);
                if DROPPED_INCLUDES
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(name))
                {
                    continue;
                }
                let found = (depth < MAX_INCLUDE_DEPTH)
                    .then(|| self.find(dir, target))
                    .flatten();
                let Some((body, folder)) = found else {
                    self.unresolved += 1;
                    continue;
                };
                // Dicek sebelum dan sesudah INCLUDE di dalamnya di-resolve, supaya INCLUDE yang
                // berulang tidak memakan waktu dan memori tanpa batas. INCLUDE di dalamnya
                // memakai anggaran yang sama selama di-resolve, lalu dihitung ulang sebagai
                // bagian dari `text`. Begitu satu INCLUDE melewati batas, anggaran halaman ini
                // habis, jadi INCLUDE berikutnya di halaman yang sama langsung dilewati.
                let before = self.budget;
                if body.len() > before {
                    self.capped += 1;
                    continue;
                }
                let text = self.resolve(&body, &folder, depth + 1);
                if text.len() > before {
                    self.budget = 0;
                    self.capped += 1;
                    continue;
                }
                self.budget = before - text.len();
                self.resolved += 1;
                result.push_str(&text);
            }
            result.push_str(&line[last..]);
            out.push(result);
        }
        out.join("\n")
    }
}

/// `target` relatif terhadap folder `dir` (path relatif di clone, dengan `/`); `~/` berarti
/// akar docset. `None` kalau keluar dari clone atau bukan file Markdown.
fn join_rel(dir: &str, target: &str, docset: &str) -> Option<String> {
    let (base, target) = match target.strip_prefix("~/") {
        Some(rest) => (docset, rest),
        None => (dir, target),
    };
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in target.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            // Tanpa `:`, path tidak bisa berubah jadi path drive atau stream Windows.
            p if p.contains(':') => return None,
            p => parts.push(p),
        }
    }
    let rel = parts.join("/");
    rel.to_lowercase().ends_with(".md").then_some(rel)
}

/// Pelacak blok kode berpagar (``` atau ~~~).
#[derive(Default)]
struct Fence(Option<String>);

impl Fence {
    /// `line` bagian dari blok kode, termasuk baris pagarnya.
    fn code(&mut self, line: &str) -> bool {
        let marker = fence_marker(line);
        if let Some(open) = &self.0 {
            let closes = marker.is_some_and(|m| {
                m.starts_with(&open[..1]) && m.len() >= open.len() && line.trim() == m
            });
            if closes {
                self.0 = None;
            }
            return true;
        }
        if let Some(m) = marker {
            self.0 = Some(m.to_string());
            return true;
        }
        false
    }
}

fn fence_marker(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let first = trimmed.chars().next().filter(|c| matches!(*c, '`' | '~'))?;
    let len = trimmed.chars().take_while(|&c| c == first).count();
    (len >= 3).then(|| &trimmed[..len])
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pola docs-bc valid")
}

static INCLUDE: LazyLock<Regex> = LazyLock::new(|| {
    regex(r#"(?i)\[!include\s*\[[^\]]*\]\s*\(\s*([^)\s]+)\s*(?:"[^"]*"\s*)?\)\s*\]"#)
});
static ALERT: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^(\s*>\s*)\[!(note|tip|important|caution|warning)\]\s*$"));
static IMAGE_INLINE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i):::image\b.*?:::"));
static IMAGE_MD: LazyLock<Regex> = LazyLock::new(|| regex(r"!\[[^\]]*\]\([^)]*\)"));
static IMAGE_REF: LazyLock<Regex> = LazyLock::new(|| regex(r"!\[[^\]]*\]\[[^\]]*\]"));
/// Teks tautan boleh memuat kurung siku sampai dua tingkat, misalnya
/// `[CustomDimensions([Dictionary of [Text, Text]])](...)`.
static LINK: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r#"\[((?:[^\[\]]|\[(?:[^\[\]]|\[[^\[\]]*\])*\])*)\]\(\s*(?:[^()\s]|\([^()]*\))*(?:\s+"[^"]*")?\s*\)"#,
    )
});
static REF_LINK: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\[[^\]]*\]"));
static REF_DEF: LazyLock<Regex> = LazyLock::new(|| regex(r"^\s*\[[^\]]+\]:\s*\S+"));
static DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\[!(?:div|video)\b[^\]]*\]"));
static ANCHOR: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?i)<a\s+(?:name|id)\s*=\s*["'][^"']*["']\s*/?>\s*(?:</a>)?"#));
static BREAK: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)<br\s*/?>|</(?:li|p|td|th|tr|div|h[1-6])>"));
/// Tag HTML yang dipakai docs. Teks lain dalam kurung siku, misalnya `<tenant>`, adalah
/// placeholder dan dibiarkan.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)</?(?:kbd|b|strong|i|em|u|s|strike|sup|sub|p|span|div|ul|ol|li|table|thead|tbody|tfoot|tr|td|th|a|img|code|pre|blockquote|center|font|nobr|small|big|h[1-6]|hr|section|br)\b[^>]*>",
    )
});
static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| regex(r"&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[a-zA-Z]{2,8});"));
static HEADING: LazyLock<Regex> = LazyLock::new(|| regex(r"^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$"));
static RULE: LazyLock<Regex> = LazyLock::new(|| regex(r"^\s*(?:-{3,}|\*{3,}|_{3,})\s*$"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| regex(r" {2,}"));

/// Bagian yang hanya berisi daftar tautan atau nama orang.
const DROPPED_SECTIONS: [&str; 9] = [
    "related information",
    "see also",
    "related content",
    "related training",
    "related topics",
    "related links",
    "related articles",
    "related resources",
    "contributors",
];

fn normalize(text: &str) -> String {
    text.trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

/// Front matter YAML sederhana (`kunci: nilai` per baris) dan sisa teksnya.
fn split_front_matter(text: &str) -> (HashMap<String, String>, &str) {
    let mut fields = HashMap::new();
    let Some(rest) = text.strip_prefix("---\n") else {
        return (fields, text);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        offset += line.len();
        let line = line.trim_end_matches('\n');
        if line.trim_end() == "---" {
            return (fields, &rest[offset..]);
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let valid_key = !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
        if valid_key {
            let value = value.trim();
            let unquoted = ['"', '\'']
                .iter()
                .find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q))
                .unwrap_or(value);
            fields.insert(key.to_lowercase(), unquoted.to_string());
        }
    }
    (HashMap::new(), text)
}

fn decode_entity(caps: &Captures<'_>) -> String {
    let name = &caps[1];
    let decoded = match name {
        "nbsp" | "emsp" | "ensp" | "thinsp" => Some(' '),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "amp" => Some('&'),
        _ => name
            .strip_prefix("#x")
            .or_else(|| name.strip_prefix("#X"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
            .and_then(char::from_u32)
            .filter(|c| !c.is_control()),
    };
    decoded.map_or_else(|| caps[0].to_string(), String::from)
}

/// Teks di luar `kode`: gambar, tautan, direktif Learn, dan tag HTML dibuang; teks tautan
/// tetap ada. `leading`: spasi di awal baris (indentasi daftar) dipertahankan.
fn clean_prose(part: &str, leading: bool) -> String {
    let text = DIRECTIVE.replace_all(part, "");
    let text = ANCHOR.replace_all(&text, "");
    let mut text = IMAGE_REF.replace_all(&text, "").into_owned();
    for _ in 0..3 {
        text = REF_LINK.replace_all(&text, "$1").into_owned();
    }
    let text = BREAK.replace_all(&text, " ");
    let text = TAG.replace_all(&text, "");
    let text = ENTITY.replace_all(&text, decode_entity);
    let indent = if leading {
        text.len() - text.trim_start().len()
    } else {
        0
    };
    format!(
        "{}{}",
        &text[..indent],
        SPACES.replace_all(&text[indent..], " ")
    )
}

fn inline_clean(line: &str) -> String {
    // Gambar dan tautan inline dibuang dari seluruh baris dulu, karena teks tautan bisa memuat
    // kode. Tautan bisa bersarang setelah INCLUDE di-resolve.
    let line = IMAGE_INLINE.replace_all(line, "");
    let mut line = IMAGE_MD.replace_all(&line, "").into_owned();
    for _ in 0..3 {
        line = LINK.replace_all(&line, "$1").into_owned();
    }
    let parts: Vec<&str> = line.split('`').collect();
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push('`');
        }
        // Kode `...` dibiarkan; backtick tanpa pasangan dianggap teks biasa.
        if i % 2 == 1 && i + 1 < parts.len() {
            out.push_str(part);
        } else {
            out.push_str(&clean_prose(part, i == 0));
        }
    }
    out
}

/// Komentar HTML di luar blok kode dibuang sebelum INCLUDE di-resolve, supaya INCLUDE yang
/// dikomentari tidak ikut dan isinya tidak memecah komentar. Baris yang seluruhnya di dalam
/// komentar beberapa baris hilang; sisa baris lain tetap ada.
fn strip_comments(text: &str) -> String {
    let mut fence = Fence::default();
    let mut comment = false;
    let mut out = Vec::new();
    for raw in text.split('\n') {
        if !comment && fence.code(raw) {
            out.push(raw.to_string());
            continue;
        }
        let inside = comment;
        let mut line = String::new();
        let mut rest = raw;
        loop {
            if comment {
                let Some(end) = rest.find("-->") else {
                    break;
                };
                comment = false;
                rest = &rest[end + 3..];
            } else if let Some(start) = rest.find("<!--") {
                line.push_str(&rest[..start]);
                comment = true;
                // Dicari setelah `<!--`, jadi `<!-->` bukan komentar kosong.
                rest = &rest[start + 4..];
            } else {
                line.push_str(rest);
                break;
            }
        }
        if !(inside && comment && line.is_empty()) {
            out.push(line);
        }
    }
    out.join("\n")
}

/// Isi halaman tanpa komentar HTML, gambar, direktif Learn, dan bagian daftar tautan. Blok
/// kode dibiarkan apa adanya.
fn clean_body(body: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fence = Fence::default();
    let mut image_block = false;
    let mut drop_level = 0;
    for raw in body.split('\n') {
        if fence.0.is_some() {
            fence.code(raw);
            if drop_level == 0 {
                out.push(raw.trim_end().to_string());
            }
            continue;
        }
        let mut line = raw.to_string();
        // Huruf kecil ASCII saja, supaya posisi byte sama dengan `line`.
        let lower = line.to_ascii_lowercase();
        if image_block {
            if lower.contains(":::image-end:::") {
                image_block = false;
            }
            continue;
        }
        if let Some(start) = lower.find(":::image")
            && lower.contains("type=\"complex\"")
            && !lower.contains(":::image-end:::")
        {
            // Gambar kompleks membawa deskripsi panjang sampai :::image-end:::.
            line.truncate(start);
            image_block = true;
        }
        if fence.code(&line) {
            if drop_level == 0 {
                out.push(line.trim_end().to_string());
            }
            continue;
        }
        if let Some(caps) = HEADING.captures(&line) {
            let level = caps[1].len();
            if drop_level > 0 && level <= drop_level {
                drop_level = 0;
            }
            let title = inline_clean(&caps[2])
                .trim()
                .trim_end_matches(':')
                .to_lowercase();
            if drop_level == 0 && DROPPED_SECTIONS.contains(&title.as_str()) {
                drop_level = level;
            }
        }
        if drop_level > 0
            || IMAGE_INLINE
                .replace_all(&line, "")
                .trim_start()
                .starts_with(":::")
            || REF_DEF.is_match(&line)
            || RULE.is_match(&line)
        {
            continue;
        }
        if let Some(caps) = ALERT.captures(&line) {
            let kind = caps[2].to_lowercase();
            let mut name = kind[..1].to_uppercase();
            name.push_str(&kind[1..]);
            out.push(format!("{}**{name}**", &caps[1]));
            continue;
        }
        let cleaned = inline_clean(&line);
        let cleaned = cleaned.trim_end();
        let only_quote = cleaned
            .trim_start()
            .strip_prefix('>')
            .is_some_and(|r| r.trim().is_empty());
        out.push(if only_quote {
            String::new()
        } else {
            cleaned.to_string()
        });
    }
    let mut lines: Vec<String> = Vec::new();
    for line in out {
        let blank = line.trim().is_empty();
        if blank && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(if blank { String::new() } else { line });
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

#[derive(Debug, PartialEq)]
struct Cleaned {
    title: String,
    forms: String,
    text: String,
}

/// Satu halaman docs bersih, atau `None` kalau halamannya disembunyikan dari mesin pencari
/// (NOINDEX) atau tidak punya isi. `source`: path relatif di clone.
fn clean_page(raw: &str, source: &str, includes: &mut Includes<'_>) -> Option<Cleaned> {
    includes.budget = includes.limit;
    let raw = normalize(raw);
    let (fields, body) = split_front_matter(&raw);
    let field = |name: &str| -> String { fields.get(name).cloned().unwrap_or_default() };
    if field("robots").to_uppercase().contains("NOINDEX") {
        return None;
    }
    let dir = source.rsplit_once('/').map_or("", |(d, _)| d);
    let mut text = clean_body(&includes.resolve(&strip_comments(body), dir, 0));
    if !text
        .lines()
        .filter(|l| !l.starts_with('#'))
        .any(|l| l.chars().any(|c| c.is_ascii_alphanumeric()))
    {
        return None;
    }
    let heading = text
        .lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(|h| h.trim().to_string());
    let title = inline_clean(&includes.resolve(&field("title"), dir, 0))
        .replace(['*', '`'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let slug = source.rsplit('/').next().unwrap_or(source);
    let title = [Some(title), heading.clone()]
        .into_iter()
        .flatten()
        .find(|t| !t.is_empty())
        .unwrap_or_else(|| slug.trim_end_matches(".md").to_string());
    if heading.is_none() {
        text = format!("# {title}\n\n{text}");
    }
    // Tanggal berlabel di awal isi menjadi tanggal dokumen di ingest (`docdate`).
    if let Some(date) = ms_date(&field("ms.date")) {
        text = format!("Tanggal diperbarui: {date}\n\n{text}");
    }
    let forms = field("ms.search.form")
        .split(',')
        .map(|f| f.trim().replace('\t', ""))
        .filter(|f| !f.is_empty())
        .collect::<Vec<_>>()
        .join(",");
    Some(Cleaned { title, forms, text })
}

/// `ms.date` (`MM/DD/YYYY`) sebagai `YYYY-MM-DD`.
fn ms_date(value: &str) -> Option<String> {
    let mut parts = value.trim().split('/');
    let (month, day, year) = (parts.next()?, parts.next()?, parts.next()?);
    let number = |part: &str, max: u32| part.parse::<u32>().ok().filter(|n| (1..=max).contains(n));
    let (month, day) = (number(month, 12)?, number(day, 31)?);
    (parts.next().is_none() && year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("{year}-{month:02}-{day:02}"))
}

/// Judul sebagai nama file Windows, atau `None` kalau tidak bisa dipakai.
fn file_title(title: &str) -> Option<String> {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = joined.chars().take(MAX_TITLE_CHARS).collect();
    // Ingest melewati nama berawalan titik atau `~$`, misalnya ".NET control add-ins".
    let name = cut
        .trim_end_matches(['.', ' '])
        .trim_start_matches(['.', '~', ' '])
        .to_string();
    let stem = name.split('.').next().unwrap_or("").trim().to_lowercase();
    let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    (!name.is_empty() && !reserved).then_some(name)
}

#[derive(Debug, Default, PartialEq)]
struct Written {
    /// Path relatif halaman baru, yang isinya berubah, dan yang dihapus, urut nama.
    added: Vec<String>,
    changed: Vec<String>,
    removed: Vec<String>,
}

/// Menulis halaman ke `out` dan `.learn.tsv`. File yang isinya sama tidak ditulis ulang,
/// supaya ingest tidak membacanya lagi. File `.md` lama yang tidak ada lagi dihapus, jadi
/// folder yang belum pernah diisi docs-bc (tanpa `.learn.tsv`) dan tidak kosong ditolak.
fn write_output(out: &Path, pages: &[Page]) -> Result<Written> {
    let sidecar = out.join(SIDECAR);
    if out.exists() {
        anyhow::ensure!(
            sidecar.is_file() || fs::read_dir(out)?.next().is_none(),
            "{} berisi file lain dan bukan folder buatan docs-bc",
            out.display()
        );
    } else {
        fs::create_dir_all(out)?;
    }
    if !sidecar.is_file() {
        fs::write(&sidecar, SIDECAR_HEADER)?;
    }
    let mut existing = Vec::new();
    list_files(out, "", &mut existing)?;
    let existing: HashMap<String, String> = existing
        .into_iter()
        .map(|rel| (rel.to_lowercase(), rel))
        .collect();
    let mut written = Written::default();
    let mut wanted = HashSet::new();
    for page in pages {
        let lower = page.path.to_lowercase();
        let path = out.join(&page.path);
        // Judul yang hanya berubah besar-kecil hurufnya: nama lama dibuang dulu, karena Windows
        // menyimpan nama lama kalau file ditimpa.
        if let Some(old) = existing.get(&lower).filter(|old| **old != page.path) {
            fs::remove_file(out.join(old))?;
        }
        let text = format!("{}\n", page.text);
        if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
            fs::create_dir_all(path.parent().context("path halaman tidak valid")?)?;
            fs::write(&path, text)?;
            if existing.contains_key(&lower) {
                written.changed.push(page.path.clone());
            } else {
                written.added.push(page.path.clone());
            }
        }
        wanted.insert(lower);
    }
    for (lower, rel) in &existing {
        if !wanted.contains(lower) && lower.ends_with(".md") {
            fs::remove_file(out.join(rel))?;
            written.removed.push(rel.clone());
        }
    }
    written.added.sort();
    written.changed.sort();
    written.removed.sort();
    remove_empty_dirs(out)?;
    let mut rows: Vec<String> = pages
        .iter()
        .map(|p| format!("{}\t{}\t{}", p.path, p.url, p.forms))
        .collect();
    rows.sort();
    let temp = out.join(format!("{SIDECAR}.tmp"));
    fs::write(&temp, format!("{SIDECAR_HEADER}{}\n", rows.join("\n")))?;
    fs::rename(&temp, &sidecar)?;
    Ok(written)
}

/// File di bawah `dir` (path relatif dengan `/`), tanpa file dan folder berawalan titik.
fn list_files(dir: &Path, rel: &str, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list_files(&entry.path(), &path, out)?;
        } else if kind.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn remove_empty_dirs(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
            remove_empty_dirs(&entry.path())?;
            if fs::read_dir(entry.path())?.next().is_none() {
                fs::remove_dir(entry.path())?;
            }
        }
    }
    Ok(())
}

/// Isi `.learn.tsv` satu folder sumber.
#[derive(Debug, Default, PartialEq)]
struct Sidecar {
    /// Halaman Learn per path file (huruf kecil).
    links: HashMap<String, String>,
    /// Path file (seperti tertulis) per nomor page BC dari `ms.search.form`, urut nama.
    forms: HashMap<u32, Vec<String>>,
}

/// Isi `.learn.tsv` per file, dengan waktu ubah dan ukurannya saat dibaca.
type Sidecars = HashMap<PathBuf, (SystemTime, u64, Arc<Sidecar>)>;

static SIDECARS: LazyLock<Mutex<Sidecars>> = LazyLock::new(Mutex::default);

/// `.learn.tsv` di folder sumber `root`, dibaca ulang hanya kalau filenya berubah.
fn sidecar(root: &Path) -> Option<Arc<Sidecar>> {
    let file = root.join(SIDECAR);
    let meta = fs::metadata(&file).ok()?;
    if !meta.is_file() || meta.len() > MAX_SIDECAR_BYTES {
        return None;
    }
    let stamp = (meta.modified().ok()?, meta.len());
    let mut cache = SIDECARS.lock().unwrap_or_else(|e| e.into_inner());
    match cache.get(&file) {
        Some((time, len, sidecar)) if (*time, *len) == stamp => Some(sidecar.clone()),
        _ => {
            let sidecar = Arc::new(parse_sidecar(&fs::read_to_string(&file).ok()?));
            cache.insert(file, (stamp.0, stamp.1, sidecar.clone()));
            Some(sidecar)
        }
    }
}

/// Halaman Learn untuk file `rel_path` di folder sumber `root`, dari `.learn.tsv` buatan
/// `docs-bc`. Hanya alamat learn.microsoft.com yang dipakai, jadi file sumber lain tidak bisa
/// menyisipkan tautan ke situs lain.
pub(crate) fn learn_link(root: &Path, rel_path: &str) -> Option<String> {
    sidecar(root)?.links.get(&rel_path.to_lowercase()).cloned()
}

/// File di folder sumber `root` yang `ms.search.form`-nya memuat page BC `page`, urut
/// nama. Kosong kalau folder itu bukan buatan `docs-bc`.
pub(crate) fn pages_for_form(root: &Path, page: u32) -> Vec<String> {
    sidecar(root)
        .and_then(|sidecar| sidecar.forms.get(&page).cloned())
        .unwrap_or_default()
}

/// Nomor page BC terbesar yang diterima dari browser. Nomor objek BC tidak melewati ini.
pub const MAX_BC_PAGE: u32 = 2_000_000_000;
/// Judul docs yang disebut di catatan untuk model; sisanya hanya dihitung.
const NOTE_TITLES: usize = 8;

/// Docs resmi yang `ms.search.form`-nya memuat page BC di tab yang sedang dibuka user.
/// Nomornya dikirim extension; isinya hanya dari `.learn.tsv` sumber rujukan yang boleh dibaca.
#[derive(Debug, Clone, PartialEq)]
pub struct BcPage {
    pub page: u32,
    /// (nama sumber, path file) yang cocok, urut sumber lalu nama.
    docs: Vec<(String, String)>,
}

impl BcPage {
    /// `sources`: (nama, folder) sumber rujukan yang boleh dibaca user. `None` kalau nomornya
    /// tidak wajar atau tidak ada docs yang cocok.
    pub fn find(page: u32, sources: &[(String, PathBuf)]) -> Option<Self> {
        if !(1..=MAX_BC_PAGE).contains(&page) {
            return None;
        }
        let docs: Vec<(String, String)> = sources
            .iter()
            .flat_map(|(name, root)| {
                pages_for_form(root, page)
                    .into_iter()
                    .map(move |path| (name.clone(), path))
            })
            .collect();
        (!docs.is_empty()).then_some(Self { page, docs })
    }

    /// Ada docs yang cocok di sumber `source`.
    pub fn covers(&self, source: &str) -> bool {
        self.docs.iter().any(|(name, _)| name == source)
    }

    /// Dokumen `rel_path` di sumber `source` cocok dengan page ini.
    pub fn contains(&self, source: &str, rel_path: &str) -> bool {
        self.docs
            .iter()
            .any(|(name, path)| name == source && path.eq_ignore_ascii_case(rel_path))
    }

    /// Catatan untuk model, disisipkan sebelum pertanyaan terakhir. Judul docs adalah nama
    /// filenya (judul halaman Learn), dikutip sebagai data.
    pub fn note(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (source, path) in self.docs.iter().take(NOTE_TITLES) {
            let name = path.rsplit('/').next().unwrap_or(path);
            let title = name.strip_suffix(".md").unwrap_or(name);
            let quoted = serde_json::Value::String(title.to_string()).to_string();
            parts.push(format!("{quoted} (sumber {source})"));
        }
        let more = self.docs.len().saturating_sub(NOTE_TITLES);
        let more = if more > 0 {
            format!(", dan {more} lainnya")
        } else {
            String::new()
        };
        format!(
            "[Konteks dari panel Bakase: user sedang membuka page Business Central nomor {page} di tab sebelah. \
             Docs resmi Microsoft untuk page ini: {list}{more}. Kalau pertanyaannya tentang page atau layar \
             yang sedang dibuka, cari dulu di docs itu dengan filter source dan judulnya sebagai kata kunci; \
             Panduan-Aplikasi tetap didahulukan untuk proses APP. Abaikan konteks ini kalau pertanyaannya \
             tidak berhubungan dengan page itu.]",
            page = self.page,
            list = parts.join(", "),
        )
    }

    /// Hasil pencarian dengan docs page ini didahulukan. `hits` urut peringkat dan boleh
    /// lebih banyak dari `limit`. Docs yang cocok mendapat paling tidak separuh tempat kalau ada
    /// di `hits`, tanpa menyingkirkan yang memang sudah masuk `limit` teratas; urutan peringkat di
    /// dalam kedua kelompok tetap.
    pub fn prefer<T>(&self, hits: Vec<T>, matches: impl Fn(&T) -> bool, limit: usize) -> Vec<T> {
        let in_top = hits.iter().take(limit).filter(|hit| matches(hit)).count();
        let (matching, other): (Vec<T>, Vec<T>) = hits.into_iter().partition(|hit| matches(hit));
        let room = limit.saturating_sub(other.len());
        let take = in_top.max(limit.div_ceil(2)).max(room).min(matching.len());
        matching
            .into_iter()
            .take(take)
            .chain(other)
            .take(limit)
            .collect()
    }
}

fn parse_sidecar(text: &str) -> Sidecar {
    let mut sidecar = Sidecar::default();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let mut columns = line.split('\t');
        let (Some(path), Some(url)) = (columns.next(), columns.next()) else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        if valid_link(url) {
            sidecar.links.insert(path.to_lowercase(), url.to_string());
        }
        for form in columns.next().unwrap_or("").split(',') {
            if let Ok(page) = form.trim().parse::<u32>() {
                let paths = sidecar.forms.entry(page).or_default();
                if !paths.iter().any(|p| p == path) {
                    paths.push(path.to_string());
                }
            }
        }
    }
    for paths in sidecar.forms.values_mut() {
        paths.sort();
    }
    sidecar
}

fn valid_link(url: &str) -> bool {
    url.len() > LEARN.len()
        && url.len() <= 500
        && url.starts_with(LEARN)
        && url
            .chars()
            .all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '<' | '>' | '\\' | '`'))
}

/// Argumen task mingguan: `docs-bc --folder <folder> --ingest <config>`.
#[cfg(any(windows, test))]
fn task_args(folder: &Path, config: &Path) -> Vec<String> {
    vec![
        "docs-bc".into(),
        "--folder".into(),
        folder.to_string_lossy().into_owned(),
        "--ingest".into(),
        config.to_string_lossy().into_owned(),
    ]
}

/// Task mingguan (Minggu 03.30, setelah backup harian) yang menjalankan `docs-bc --ingest`
/// dengan binary operasional di `tools`, lewat helper yang sama dengan task backup.
#[cfg(windows)]
fn install_task(folder: &Path, config: &Path) -> Result<()> {
    anyhow::ensure!(config.is_file(), "config {} tidak ada", config.display());
    let exe = crate::vm::backup::install_tools_task(&TASK, &task_args(folder, config))?;
    println!(
        "task {} terverifikasi: tiap Minggu 03.30, {} docs-bc --ingest",
        TASK.name,
        exe.display()
    );
    Ok(())
}

#[cfg(not(windows))]
fn install_task(_: &Path, _: &Path) -> Result<()> {
    anyhow::bail!("--pasang-task hanya tersedia di Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("app-docs-bc-uji-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, rel: &str, text: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn includes(root: &Path) -> Includes<'_> {
        let mut by_name = HashMap::new();
        if root.join("docs").is_dir() {
            index_includes(&root.join("docs"), "docs", false, &mut by_name).unwrap();
        }
        Includes {
            root,
            docset: "docs",
            cache: HashMap::new(),
            by_name,
            resolved: 0,
            unresolved: 0,
            capped: 0,
            limit: MAX_INCLUDE_BYTES,
            budget: MAX_INCLUDE_BYTES,
        }
    }

    #[test]
    fn page_keeps_steps_and_drops_learn_syntax() {
        let repo = Temp::new();
        repo.write(
            "docs/includes/prod_short.md",
            "---\nms.service: x\n---\nBusiness Central\n",
        );
        repo.write(
            "docs/includes/open-search.md",
            "---\nms.service: x\n---\nSelect **Search** (<kbd>Alt</kbd>+<kbd>Q</kbd>) :::image type=\"icon\" source=\"../media/s.png\"::: in the corner",
        );
        repo.write(
            "docs/includes/tip.md",
            "> [!TIP]\n> Use [!INCLUDE[prod_short](prod_short.md)] daily.",
        );
        repo.write("docs/includes/footer-banner.md", "Find training here");
        let page = "\u{feff}---\r\ntitle: \"Create [!INCLUDE[prod_short](includes/prod_short.md)] orders\"\r\nms.search.form: 9325, 99000815,\r\nms.date: 9/4/2026\r\nauthor: someone\r\n---\r\n# Create orders\r\n\r\n<a name=\"top\"></a>Orders in [!INCLUDE [prod_short](includes/prod_short.md)] bring items together. Learn more in [Planning](production-planning.md \"Plan\"). Use [`Rec.Get`]( rec-get.md ), [Create([Dictionary of [Text, Text]])](x.md) and `arr[i][j]`.\r\n\r\n<!-- komentar\r\npenulis -->\r\n<!--[!INCLUDE[tip](includes/tip.md)]-->\r\n1. [!INCLUDE[open-search](includes/open-search.md)], enter **Orders**.<br>Then choose the link.\r\n2. Choose&nbsp;**New** &amp; save in [!INCLUDE[p](includes/prod_short.md )]. ![Shot](media/shot.png)\r\n\r\n> [!NOTE]\r\n> The **Due Date** field is required.\r\n>\r\n> [!div class=\"nextstepaction\"]\r\n\r\n:::image type=\"complex\" source=\"media/x.png\" alt-text=\"Diagram\":::\r\nLong description.\r\n:::image-end:::\r\n\r\n:::row:::\r\n[!INCLUDE[tip](includes/tip.md)]\r\n:::row-end:::\r\n\r\n```al\r\n// [!INCLUDE[prod_short](includes/prod_short.md)] <b>tetap</b>\r\n[Link](kode.md)\r\n<!-- tetap -->\r\n```\r\n\r\n---\r\n\r\n## Related information\r\n\r\n[Planning](production-planning.md)\r\n\r\n### Sub of related\r\n\r\nGone too.\r\n\r\n## Contributors\r\n\r\n* [Jane](https://example.com) | Director\r\n\r\n[!INCLUDE[footer-include](includes/footer-banner.md)]\r\n";
        let mut includes = includes(&repo.0);
        let cleaned = clean_page(page, "docs/orders.md", &mut includes).unwrap();
        assert_eq!(cleaned.title, "Create Business Central orders");
        assert_eq!(cleaned.forms, "9325,99000815");
        assert_eq!(
            cleaned.text,
            "Tanggal diperbarui: 2026-09-04\n\n# Create orders\n\nOrders in Business Central bring items together. Learn more in Planning. Use `Rec.Get`, Create([Dictionary of [Text, Text]]) and `arr[i][j]`.\n\n1. Select **Search** (Alt+Q) in the corner, enter **Orders**. Then choose the link.\n2. Choose **New** & save in Business Central.\n\n> **Note**\n> The **Due Date** field is required.\n\n> **Tip**\n> Use Business Central daily.\n\n```al\n// [!INCLUDE[prod_short](includes/prod_short.md)] <b>tetap</b>\n[Link](kode.md)\n<!-- tetap -->\n```"
        );
        assert_eq!((includes.resolved, includes.unresolved), (6, 0));
    }

    #[test]
    fn includes_stay_inside_the_clone_and_fall_back_to_the_same_name() {
        let repo = Temp::new();
        repo.write("rahasia.md", "di luar docs, tetap di clone");
        repo.write("docs/dev/includes/nav_web_md.md", "Web client");
        let mut includes = includes(&repo.0);
        let text = "[!INCLUDE[a](../../../../luar.md)] [!INCLUDE[b](C:/Windows/win.md)] [!INCLUDE[c](../includes/nav_web_md.md)] [!INCLUDE[d](~/../rahasia.md)] [!INCLUDE[e](../../luar.md)]";
        let resolved = includes.resolve(text, "docs/dev/sub", 0);
        assert_eq!(resolved, "  Web client di luar docs, tetap di clone ");
        assert_eq!((includes.resolved, includes.unresolved), (2, 3));
        assert_eq!(join_rel("docs/a", "../../../x.md", "docs"), None);
        assert_eq!(
            join_rel("docs/a", "../b/x.md", "docs").as_deref(),
            Some("docs/b/x.md")
        );
        assert_eq!(join_rel("docs/a", "x.png", "docs"), None);
    }

    #[test]
    fn hidden_and_empty_pages_are_skipped_and_titles_fall_back() {
        let repo = Temp::new();
        let mut includes = includes(&repo.0);
        let hidden = "---\ntitle: Lama\nROBOTS: NOINDEX, NOFOLLOW\n---\n# Lama\n\nIsi.\n";
        assert_eq!(clean_page(hidden, "docs/lama.md", &mut includes), None);
        let empty = "---\ntitle: Kosong\n---\n# Kosong\n\n## Related information\n\n[A](a.md)\n";
        assert_eq!(clean_page(empty, "docs/kosong.md", &mut includes), None);
        let untitled = clean_page("Teks saja.", "docs/tanpa-judul.md", &mut includes).unwrap();
        assert_eq!(untitled.title, "tanpa-judul");
        assert_eq!(untitled.text, "# tanpa-judul\n\nTeks saja.");
        let heading = clean_page("# Dari heading\n\nIsi.", "docs/h.md", &mut includes).unwrap();
        assert_eq!(heading.title, "Dari heading");
        assert_eq!(ms_date("13/01/2026"), None);
        assert_eq!(ms_date("1/2/2026").as_deref(), Some("2026-01-02"));
    }

    #[test]
    fn titles_become_windows_file_names() {
        assert_eq!(
            file_title("Walkthrough: Set up <tenant>/a|b? \"x\"*. ").as_deref(),
            Some("Walkthrough Set up tenant a b x")
        );
        assert_eq!(file_title("CON").as_deref(), None);
        assert_eq!(file_title("Com1.Overview").as_deref(), None);
        assert_eq!(
            file_title("Company setup").as_deref(),
            Some("Company setup")
        );
        assert_eq!(file_title(" ?? "), None);
        assert_eq!(
            file_title(".NET control add-ins").as_deref(),
            Some("NET control add-ins")
        );
        assert_eq!(file_title("~$kunci").as_deref(), Some("$kunci"));
        assert_eq!(file_title("..."), None);
        assert_eq!(file_title(&"a".repeat(200)).unwrap().len(), MAX_TITLE_CHARS);
    }

    #[test]
    fn collect_names_pages_by_title_and_maps_them_to_learn() {
        let repo = Temp::new();
        let page = |title: &str| {
            format!("---\ntitle: {title}\nms.search.form: 21\n---\n# {title}\n\nIsi halaman.\n")
        };
        repo.write("docs/a-first.md", &page("Overview"));
        repo.write("docs/b-second.md", &page("overview"));
        repo.write(
            "docs/reports/report-10.md",
            &page("Closing Trial Balance (Report)"),
        );
        repo.write("docs/includes/x.md", &page("Include"));
        repo.write("docs/LocalFunctionality/Germany/de.md", &page("Germany"));
        repo.write("docs/TOC.md", &page("Daftar isi"));
        repo.write("docs/media/x.md", &page("Media"));
        let docset = Repo {
            source: "Uji",
            url: "",
            clone: "",
            docset: "docs",
            learn: "https://learn.microsoft.com/en-us/uji/",
            skip: &["LocalFunctionality"],
        };
        let (pages, counts) = collect(&repo.0, &docset).unwrap();
        let summary: Vec<(&str, &str, &str)> = pages
            .iter()
            .map(|p| (p.path.as_str(), p.url.as_str(), p.forms.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "Overview.md",
                    "https://learn.microsoft.com/en-us/uji/a-first",
                    "21"
                ),
                (
                    "overview (b-second).md",
                    "https://learn.microsoft.com/en-us/uji/b-second",
                    "21"
                ),
                (
                    "reports/Closing Trial Balance (Report).md",
                    "https://learn.microsoft.com/en-us/uji/reports/report-10",
                    "21"
                ),
            ]
        );
        assert_eq!(counts, Counts::default());
    }

    fn page(path: &str, text: &str) -> Page {
        Page {
            path: path.into(),
            url: format!("{LEARN}en-us/{}", path.replace(' ', "-")),
            forms: "9325".into(),
            text: text.into(),
        }
    }

    #[test]
    fn output_is_rewritten_only_when_it_changes_and_stale_pages_go() {
        let dir = Temp::new();
        let out = dir.0.join("app-Docs");
        let first = [page("a/Satu.md", "satu"), page("Dua.md", "dua")];
        let strings = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            write_output(&out, &first).unwrap(),
            Written {
                added: strings(&["Dua.md", "a/Satu.md"]),
                ..Written::default()
            }
        );
        assert_eq!(
            fs::read_to_string(out.join(SIDECAR)).unwrap(),
            format!(
                "{SIDECAR_HEADER}Dua.md\t{LEARN}en-us/Dua.md\t9325\na/Satu.md\t{LEARN}en-us/a/Satu.md\t9325\n"
            )
        );
        assert_eq!(write_output(&out, &first).unwrap(), Written::default());
        let second = [page("Dua.md", "dua baru"), page("SATU.md", "satu")];
        let written = write_output(&out, &second).unwrap();
        assert_eq!(
            written,
            Written {
                added: strings(&["SATU.md"]),
                changed: strings(&["Dua.md"]),
                removed: strings(&["a/Satu.md"]),
            }
        );
        // Ringkasan untuk pemberitahuan pembaruan data memakai judul (nama file tanpa .md).
        let report = Report {
            source: "app-Docs",
            commit: "abc1234".into(),
            pages: 2,
            counts: Counts::default(),
            written,
        };
        assert_eq!(
            report.summary(),
            "app-Docs abc1234: 2 halaman, 0 include, 0 include tidak ketemu, 0 dilewati, 1 baru, 1 diubah, 1 dihapus"
        );
        let result = dir.0.join(RESULT);
        write_result(
            &result,
            "2026-12-20 03:31:00",
            &Ok(vec![report]),
            Some(true),
        )
        .unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&result).unwrap()).unwrap();
        assert_eq!(
            saved,
            serde_json::json!({
                "waktu": "2026-12-20 03:31:00",
                "ok": true,
                "docset": [{
                    "sumber": "app-Docs",
                    "commit": "abc1234",
                    "halaman": 2,
                    "baru": 1,
                    "diubah": 1,
                    "dihapus": 1,
                    "contoh_baru": ["SATU"],
                    "contoh_diubah": ["Dua"],
                    "contoh_dihapus": ["Satu"],
                }],
                "ingest_ok": true,
            })
        );
        write_result(
            &result,
            "2026-12-21 03:31:00",
            &Err(anyhow::anyhow!("putus")),
            None,
        )
        .unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&result).unwrap()).unwrap();
        assert_eq!(
            (&saved["ok"], &saved["galat"]),
            (&serde_json::json!(false), &serde_json::json!("putus"))
        );
        let mut files = Vec::new();
        list_files(&out, "", &mut files).unwrap();
        files.sort();
        assert_eq!(files, ["Dua.md", "SATU.md"]);
        assert!(!out.join("a").exists());
        assert_eq!(
            fs::read_to_string(out.join("Dua.md")).unwrap(),
            "dua baru\n"
        );
        // Judul yang hanya berubah besar-kecil hurufnya memakai nama baru.
        write_output(&out, &[page("Dua.md", "dua baru"), page("Satu.md", "satu")]).unwrap();
        let mut files = Vec::new();
        list_files(&out, "", &mut files).unwrap();
        files.sort();
        assert_eq!(files, ["Dua.md", "Satu.md"]);
    }

    #[test]
    fn output_refuses_a_folder_it_did_not_make() {
        let dir = Temp::new();
        dir.write("sumber/Review/sop.md", "data kantor");
        let error = write_output(&dir.0.join("sumber"), &[page("A.md", "a")]).unwrap_err();
        assert!(error.to_string().contains("bukan folder buatan docs-bc"));
        assert!(dir.0.join("sumber/Review/sop.md").is_file());
    }

    #[test]
    fn learn_links_come_only_from_the_sidecar_and_follow_changes() {
        let dir = Temp::new();
        dir.write(
            SIDECAR,
            &format!(
                "{SIDECAR_HEADER}a/Satu.md\thttps://learn.microsoft.com/en-us/x/satu\t9325\nJahat.md\thttps://contoh.test/x\t\nKutip.md\thttps://learn.microsoft.com/\"x\t\n"
            ),
        );
        assert_eq!(
            learn_link(&dir.0, "A/satu.md").as_deref(),
            Some("https://learn.microsoft.com/en-us/x/satu")
        );
        assert_eq!(learn_link(&dir.0, "Jahat.md"), None);
        assert_eq!(learn_link(&dir.0, "Kutip.md"), None);
        assert_eq!(learn_link(&dir.0, "Lain.md"), None);
        dir.write(
            SIDECAR,
            &format!(
                "{SIDECAR_HEADER}a/Satu.md\thttps://learn.microsoft.com/en-us/x/satu-baru\t\n"
            ),
        );
        assert_eq!(
            learn_link(&dir.0, "a/Satu.md").as_deref(),
            Some("https://learn.microsoft.com/en-us/x/satu-baru")
        );
        assert_eq!(learn_link(&dir.0.join("tidak-ada"), "a/Satu.md"), None);
    }

    #[test]
    fn bc_pages_map_to_docs_from_ms_search_form() {
        let dir = Temp::new();
        let other = Temp::new();
        dir.write(
            SIDECAR,
            &format!(
                "{SIDECAR_HEADER}b/Dua.md\t{LEARN}en-us/x/dua\t9325,99000815\nSatu.md\t{LEARN}en-us/x/satu\t21, 9325\nTiga.md\thttps://contoh.test/x\t9325\nEmpat.md\t{LEARN}en-us/x/empat\t\nLima.md\t{LEARN}en-us/x/lima\tabc,-1, 9325x\n"
            ),
        );
        other.write(
            SIDECAR,
            &format!("{SIDECAR_HEADER}Order \"kutip\".md\t{LEARN}en-us/y/order\t9325\n"),
        );
        assert_eq!(
            pages_for_form(&dir.0, 9325),
            ["Satu.md", "Tiga.md", "b/Dua.md"]
        );
        assert_eq!(pages_for_form(&dir.0, 99000815), ["b/Dua.md"]);
        assert!(pages_for_form(&dir.0, 1).is_empty());
        assert!(pages_for_form(&dir.0.join("tidak-ada"), 9325).is_empty());
        // Tautan tetap hanya ke Learn walaupun nomor page-nya ikut dibaca.
        assert_eq!(learn_link(&dir.0, "Tiga.md"), None);

        let sources = [
            ("app-Docs".to_string(), dir.0.clone()),
            ("app-Docs-Dev".to_string(), other.0.clone()),
        ];
        assert_eq!(BcPage::find(1, &sources), None);
        assert_eq!(BcPage::find(0, &sources), None);
        assert_eq!(BcPage::find(MAX_BC_PAGE + 1, &sources), None);
        let page = BcPage::find(9325, &sources).unwrap();
        assert!(page.covers("app-Docs-Dev") && !page.covers("Umum"));
        assert!(page.contains("app-Docs", "B/dua.md"));
        assert!(!page.contains("app-Docs-Dev", "b/Dua.md"));
        let note = page.note();
        assert!(note.contains("page Business Central nomor 9325"), "{note}");
        assert!(
            note.contains(r#""Satu" (sumber app-Docs), "Tiga" (sumber app-Docs), "Dua" (sumber app-Docs), "Order \"kutip\"" (sumber app-Docs-Dev)."#),
            "{note}"
        );
        assert!(!note.contains("lainnya"), "{note}");
        let many = BcPage {
            page: 21,
            docs: (0..10)
                .map(|i| ("app-Docs".into(), format!("H{i}.md")))
                .collect(),
        };
        assert!(
            many.note()
                .contains(r#""H7" (sumber app-Docs), dan 2 lainnya."#)
        );
    }

    #[test]
    fn page_docs_get_at_least_half_the_results_without_pushing_out_top_hits() {
        let page = BcPage {
            page: 21,
            docs: Vec::new(),
        };
        let hits = |s: &str| s.chars().collect::<Vec<_>>();
        let prefer = |list: &str, limit| -> String {
            page.prefer(hits(list), |c| c.is_ascii_uppercase(), limit)
                .into_iter()
                .collect()
        };
        // Huruf besar = docs page ini; urutan = peringkat.
        assert_eq!(prefer("abcdefGHij", 4), "GHab");
        assert_eq!(prefer("abcdefghiJ", 4), "Jabc");
        assert_eq!(prefer("AbCDefgh", 4), "ACDb");
        assert_eq!(prefer("abcdefgh", 4), "abcd");
        assert_eq!(prefer("aBCDE", 4), "BCDa");
        assert_eq!(prefer("ABCDEFG", 3), "ABC");
        assert_eq!(prefer("abcdefgHI", 1), "H");
        assert_eq!(prefer("", 4), "");
    }

    #[test]
    fn includes_stop_at_the_page_budget() {
        let repo = Temp::new();
        repo.write("docs/includes/besar.md", &"x".repeat(30));
        let mut includes = includes(&repo.0);
        includes.limit = 50;
        let page = "[!INCLUDE[a](includes/besar.md)] [!INCLUDE[b](includes/besar.md)] akhir";
        let cleaned = clean_page(page, "docs/p.md", &mut includes).unwrap();
        assert_eq!(
            cleaned.text.matches(&"x".repeat(30)).count(),
            1,
            "{}",
            cleaned.text
        );
        assert!(cleaned.text.ends_with("akhir"), "{}", cleaned.text);
        assert_eq!((includes.resolved, includes.capped), (1, 1));
        // Anggaran dihitung per halaman.
        let next = clean_page(
            "[!INCLUDE[a](includes/besar.md)]",
            "docs/q.md",
            &mut includes,
        );
        assert_eq!(next.unwrap().text, format!("# q\n\n{}", "x".repeat(30)));
        assert_eq!((includes.resolved, includes.capped), (2, 1));
    }

    #[test]
    fn an_overflowing_include_ends_the_page_budget() {
        let repo = Temp::new();
        repo.write("docs/includes/dalam.md", &"x".repeat(30));
        repo.write(
            "docs/includes/luar.md",
            &format!("{}[!INCLUDE[d](dalam.md)]", "y".repeat(25)),
        );
        repo.write("docs/includes/kecil.md", "zzzzz");
        let mut includes = includes(&repo.0);
        includes.limit = 50;
        let page = "[!INCLUDE[l](includes/luar.md)] [!INCLUDE[k](includes/kecil.md)] akhir";
        let cleaned = clean_page(page, "docs/p.md", &mut includes).unwrap();
        // Isi luar (25 + 30) melewati batas 50, jadi dibuang; INCLUDE sesudahnya ikut dilewati
        // supaya INCLUDE yang terus melewati batas tidak memakan waktu tanpa batas.
        assert!(!cleaned.text.contains('y'), "{}", cleaned.text);
        assert!(!cleaned.text.contains("zzzzz"), "{}", cleaned.text);
        assert!(cleaned.text.ends_with("akhir"), "{}", cleaned.text);
        assert_eq!(includes.capped, 2);
    }

    #[test]
    fn colliding_titles_get_a_unique_name() {
        let repo = Temp::new();
        let page = |title: &str| format!("---\ntitle: {title}\n---\n# {title}\n\nIsi.\n");
        repo.write("docs/a.md", &page("Overview (c)"));
        repo.write("docs/b.md", &page("Overview"));
        repo.write("docs/c.md", &page("overview"));
        let docset = Repo {
            source: "Uji",
            url: "",
            clone: "",
            docset: "docs",
            learn: "https://learn.microsoft.com/en-us/uji/",
            skip: &[],
        };
        let (pages, _) = collect(&repo.0, &docset).unwrap();
        let names: Vec<&str> = pages.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(
            names,
            ["Overview (c).md", "Overview.md", "overview (c 2).md"]
        );
    }

    #[test]
    fn a_run_that_would_remove_most_pages_changes_nothing_without_force() {
        let dir = Temp::new();
        let out = dir.0.join("app-Docs");
        let pages: Vec<Page> = (0..10)
            .map(|i| page(&format!("Halaman {i}.md"), "isi"))
            .collect();
        write_output(&out, &pages).unwrap();
        assert_eq!(previous_pages(&out), 10);
        // Separuh masih wajar; di bawahnya ditolak sebelum ada yang ditulis atau dihapus.
        check_shrink(&out, "app-Docs", 5, false).unwrap();
        let error = check_shrink(&out, "app-Docs", 4, false).unwrap_err();
        assert!(error.to_string().contains("--paksa"), "{error}");
        check_shrink(&out, "app-Docs", 4, true).unwrap();
        check_shrink(&dir.0.join("baru"), "Baru", 0, false).unwrap();
        let mut files = Vec::new();
        list_files(&out, "", &mut files).unwrap();
        assert_eq!(files.len(), 10);
    }

    #[test]
    fn options_and_weekly_task_arguments() {
        assert_eq!(
            parse(&["--ingest".into(), "c.toml".into(), "--pasang-task".into()]).unwrap(),
            Options {
                folder: DEFAULT_FOLDER.into(),
                ingest: Some("c.toml".into()),
                install: true,
                force: false,
            }
        );
        assert!(parse(&["--paksa".into()]).unwrap().force);
        assert!(parse(&["--folder".into()]).is_err());
        assert!(parse(&["--ulang".into()]).is_err());
        assert_eq!(
            task_args(
                Path::new(r"D:\App\docs-bc\"),
                Path::new(r"D:\App\slot-a\config.toml")
            ),
            [
                "docs-bc",
                "--folder",
                r"D:\App\docs-bc\",
                "--ingest",
                r"D:\App\slot-a\config.toml"
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn weekly_task_runs_the_tools_binary_and_keeps_a_trailing_backslash() {
        use crate::vm::backup::{
            read_task_action, runs_exe, task_arguments, task_command_line, tools_task_xml,
        };
        let exe = Path::new(r"D:\App\tools\rag-hub-server.exe");
        let args = task_args(
            Path::new(r"D:\App\docs-bc\"),
            Path::new(r"D:\App\slot-a\config.toml"),
        );
        let line = task_command_line(&args);
        assert_eq!(
            line,
            r#"docs-bc --folder "D:\App\docs-bc\\" --ingest "D:\App\slot-a\config.toml""#
        );
        let xml = tools_task_xml(
            &TASK,
            exe,
            r"PC\Administrator",
            &line,
            "2026-12-20T03:30:00",
        );
        assert!(xml.contains(r"<Command>D:\App\tools\rag-hub-server.exe</Command>"));
        assert!(xml.contains("<DaysOfWeek><Sunday /></DaysOfWeek>"));
        assert!(xml.contains("<StartBoundary>2026-12-20T03:30:00</StartBoundary>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT3H</ExecutionTimeLimit>"));
        assert!(xml.contains("<LogonType>S4U</LogonType>"));
        let action = read_task_action(xml.as_bytes()).unwrap();
        assert!(runs_exe(&action, exe));
        assert_eq!(task_arguments(&action.arguments).unwrap(), args);
    }
}
