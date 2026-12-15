use super::{InputFile, attachments, extension};
use calamine::{Data, Range, Reader, Xls, Xlsx};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::{Cursor, Read, Seek},
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Role {
    Counting,
    Legacy,
    Product,
    OnHand,
    NextUsages,
    LastProd,
}

const REQUIRED: [Role; 4] = [Role::Counting, Role::Legacy, Role::Product, Role::OnHand];

/// Judul kolom unduhan portal laporan ERP dan judul kolom query lama yang isinya sama. Setelah
/// tabel dikenali, judul lama ditambahkan ke kolom yang sama supaya pembacaan cukup satu jalur.
const ALIASES: [(Role, &str, &str); 3] = [
    (Role::Product, "productname", "name"),
    (Role::NextUsages, "site", "inventsiteid"),
    (Role::NextUsages, "batchnumber", "inventbatchid"),
];

fn detect(columns: &HashMap<String, u32>) -> Option<Role> {
    let has = |headers: &[&str]| headers.iter().all(|header| columns.contains_key(*header));
    let has_any = |headers: &[&str]| headers.iter().any(|header| columns.contains_key(*header));
    if has(&[
        "journal",
        "itemnumber",
        "site",
        "warehouse",
        "batchnumber",
        "counted",
    ]) {
        Some(Role::Counting)
    } else if has(&["period", "partnumber", "custid", "qty", "warehouse"])
        && (has(&["batch_number"]) || has(&["lotnumber", "packno"]))
    {
        Some(Role::Legacy)
    } else if has(&["itemid", "namealias", "custshortname"]) && has_any(&["name", "productname"]) {
        // Released Products report di portal laporan ERP memakai PRODUCTNAME untuk NAME.
        Some(Role::Product)
    } else if has(&["itemnumber", "site", "warehouse", "batchnumber", "on-hand"]) {
        Some(Role::OnHand)
    } else if has(&["inventsiteid", "itemid", "inventbatchid", "qty"]) {
        if has(&["receiptstatus"]) {
            Some(Role::LastProd)
        } else if has(&["issuestatus"]) {
            Some(Role::NextUsages)
        } else {
            None
        }
    } else if has(&["site", "itemid", "batchnumber", "qty", "direction"]) {
        // Inventory Transaction report di portal laporan ERP. Arah transaksi ada di kolom Direction,
        // jadi unduhan Issue maupun All bisa dipakai; baris selain Issue dilewati saat dibaca.
        Some(Role::NextUsages)
    } else {
        None
    }
}

pub(super) struct Table {
    pub role: Role,
    pub name: String,
    pub sheet: String,
    pub header_row: u32,
    columns: HashMap<String, u32>,
    range: Range<Data>,
}

impl Table {
    pub fn has(&self, header: &str) -> bool {
        self.columns.contains_key(header)
    }

    pub fn rows<const N: usize>(
        &self,
        headers: [&str; N],
    ) -> impl Iterator<Item = (u32, [&Data; N])> + '_ {
        let columns = headers.map(|header| self.columns.get(header).copied());
        let ((_, first), (last_row, last_col)) = self.range.start().zip(self.range.end()).unwrap();
        (self.header_row..=last_row).filter_map(move |row| {
            let first_cell = (first..=last_col)
                .filter_map(|col| self.range.get_value((row, col)))
                .find(|cell| !blank(cell))?;
            if matches!(
                key(&first_cell.to_string())
                    .trim_end_matches(':')
                    .trim_end(),
                "total"
                    | "subtotal"
                    | "sub total"
                    | "grand total"
                    | "jumlah"
                    | "total keseluruhan"
                    | "jumlah total"
            ) {
                return None;
            }
            Some((
                row + 1,
                columns.map(|col| {
                    col.and_then(|col| self.range.get_value((row, col)))
                        .unwrap_or(&Data::Empty)
                }),
            ))
        })
    }
}

pub(super) fn key(value: &str) -> String {
    unicase::UniCase::new(value.trim()).to_folded_case()
}

pub(super) fn blank(cell: &Data) -> bool {
    matches!(cell, Data::Empty) || matches!(cell, Data::String(s) if s.trim().is_empty())
}

pub(super) fn text(cell: &Data) -> String {
    match cell {
        Data::String(s) => s.trim().to_owned(),
        Data::Int(_) | Data::Float(_) => cell.to_string(),
        _ => String::new(),
    }
}

pub(super) fn number(cell: &Data) -> Option<f64> {
    let n = match cell {
        Data::Int(n) => *n as f64,
        Data::Float(n) => *n,
        Data::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

pub(super) struct Inputs {
    tables: Vec<Table>,
    unrecognized_files: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Destination {
    pub site: String,
    pub warehouse: String,
}

#[derive(Serialize)]
struct Period {
    period: String,
    warehouses: Vec<String>,
}

#[derive(Serialize)]
struct Detected {
    role: Role,
    file: String,
    sheet: String,
    header_row: u32,
}

#[derive(Serialize)]
pub(super) struct Preview {
    tables: Vec<Detected>,
    missing: Vec<Role>,
    unrecognized_files: Vec<String>,
    periods: Vec<Period>,
    default_period: Option<String>,
    warehouse_defaults: BTreeMap<String, Destination>,
}

impl Inputs {
    pub fn tables(&self, role: Role) -> impl Iterator<Item = &Table> {
        self.tables.iter().filter(move |table| table.role == role)
    }

    pub fn missing(&self) -> Vec<Role> {
        REQUIRED
            .into_iter()
            .filter(|&role| self.tables(role).next().is_none())
            .collect()
    }

    pub fn preview(&self) -> Preview {
        let mut periods = BTreeMap::<String, (usize, BTreeSet<String>)>::new();
        let mut warehouses = BTreeMap::<String, String>::new();
        for table in self.tables(Role::Legacy) {
            for (_, [period, warehouse]) in table.rows(["period", "warehouse"]) {
                let period = text(period);
                let warehouse = text(warehouse);
                if !period.is_empty() {
                    let (count, codes) = periods.entry(period).or_default();
                    *count += 1;
                    if !warehouse.is_empty() {
                        let code = warehouses.entry(key(&warehouse)).or_insert(warehouse);
                        codes.insert(code.clone());
                    }
                }
            }
        }
        let default_period = periods
            .iter()
            .max_by_key(|(period, (count, _))| (count, *period))
            .map(|(period, _)| period.clone());
        let periods = periods
            .into_iter()
            .rev()
            .map(|(period, (_, warehouses))| Period {
                period,
                warehouses: warehouses.into_iter().collect(),
            })
            .collect();

        let mut matches = BTreeMap::<String, BTreeMap<String, Destination>>::new();
        for table in self.tables(Role::Counting) {
            for (_, [site, warehouse]) in table.rows(["site", "warehouse"]) {
                let site = text(site);
                let warehouse = text(warehouse);
                if !site.is_empty() && !warehouse.is_empty() {
                    matches
                        .entry(key(&warehouse))
                        .or_default()
                        .entry(key(&site))
                        .or_insert(Destination { site, warehouse });
                }
            }
        }
        let warehouse_defaults = warehouses
            .into_iter()
            .filter_map(|(id, code)| {
                let choices = matches.remove(&id)?;
                (choices.len() == 1).then(|| (code, choices.into_values().next().unwrap()))
            })
            .collect();

        Preview {
            tables: self
                .tables
                .iter()
                .map(|table| Detected {
                    role: table.role,
                    file: table.name.clone(),
                    sheet: table.sheet.clone(),
                    header_row: table.header_row,
                })
                .collect(),
            missing: self.missing(),
            unrecognized_files: self.unrecognized_files.clone(),
            periods,
            default_period,
            warehouse_defaults,
        }
    }
}

pub(super) fn read(files: &[Arc<InputFile>]) -> Result<Inputs, String> {
    let mut inputs = Inputs {
        tables: Vec::new(),
        unrecognized_files: Vec::new(),
    };
    for file in files {
        if extension(&file.name).eq_ignore_ascii_case("xls") {
            let prepared = attachments::xls::prepare_uploaded_values(&file.bytes)?;
            let mut book = Xls::new(Cursor::new(prepared)).map_err(|_| unreadable())?;
            add_tables(&mut inputs, file, &mut book)?;
        } else {
            attachments::check_zip(&file.bytes, "xlsx")?;
            attachments::check_sheets(&file.bytes)?;
            let mut book = Xlsx::new(Cursor::new(&file.bytes)).map_err(|_| unreadable())?;
            add_tables(&mut inputs, file, &mut book)?;
        }
    }
    Ok(inputs)
}

fn unreadable() -> String {
    "File Excel belum bisa dibaca. Simpan ulang sebagai Excel lalu unggah lagi.".into()
}

fn add_tables<IO: Read + Seek>(
    inputs: &mut Inputs,
    file: &InputFile,
    book: &mut impl Reader<IO>,
) -> Result<(), String> {
    let before = inputs.tables.len();
    for sheet in attachments::worksheet_names(book.sheets_metadata()) {
        let range = book.worksheet_range(&sheet).map_err(|_| unreadable())?;
        let Some(((first_row, first_col), (_, last_col))) = range.start().zip(range.end()) else {
            continue;
        };
        let detected = (first_row..=1).find_map(|row| {
            let columns = (first_col..=last_col)
                .filter_map(|col| {
                    let Data::String(header) = range.get_value((row, col))? else {
                        return None;
                    };
                    let header: String = header
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .collect::<String>()
                        .to_lowercase();
                    Some((header, col))
                })
                .collect();
            detect(&columns).map(|role| (role, row + 1, columns))
        });
        if let Some((role, header_row, mut columns)) = detected {
            for (alias_role, alias, name) in ALIASES {
                if alias_role == role
                    && !columns.contains_key(name)
                    && let Some(&col) = columns.get(alias)
                {
                    columns.insert(name.to_owned(), col);
                }
            }
            inputs.tables.push(Table {
                role,
                name: file.name.clone(),
                sheet,
                header_row,
                columns,
                range: if role == Role::LastProd {
                    Range::empty()
                } else {
                    range
                },
            });
        }
    }
    if inputs.tables.len() == before {
        inputs.unrecognized_files.push(file.name.clone());
    }
    Ok(())
}
