use super::{
    input::{Destination, Inputs, Role, Table, blank, key, number, text},
    xlsx,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    period: String,
    warehouses: BTreeMap<String, Destination>,
    #[serde(default)]
    steps: Steps,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Steps {
    exact_batch: bool,
    endqty: bool,
    endqty_order: EndqtyOrder,
    next_usage: bool,
    remainder_last: bool,
}

impl Default for Steps {
    fn default() -> Self {
        Self {
            exact_batch: true,
            endqty: true,
            endqty_order: EndqtyOrder::Sheet,
            next_usage: true,
            remainder_last: true,
        }
    }
}

/// Urutan baris saat Counted diisi sampai ENDQTY.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum EndqtyOrder {
    /// Urutan baris di sheet COUNTING.
    Sheet,
    /// Batch dengan Next Usage terbesar dulu, lalu ENDQTY terkecil.
    /// Pola ini paling dekat dengan rekonsiliasi manual.
    Priority,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum Outcome {
    RowErrors { errors: Vec<Issue> },
    Complete(Box<Complete>),
}

#[derive(Serialize)]
pub(super) struct Complete {
    summary: Summary,
    errors: Vec<Issue>,
    upload: xlsx::Download,
    recon: xlsx::Download,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Issue {
    Row {
        file: String,
        sheet: String,
        row: u32,
        message: &'static str,
    },
    Group {
        group: GroupName,
        message: &'static str,
    },
}

fn row_error(table: &Table, row: u32, message: &'static str) -> Issue {
    Issue::Row {
        file: table.name.clone(),
        sheet: table.sheet.clone(),
        row,
        message,
    }
}

#[derive(Serialize)]
pub(super) struct Summary {
    pub total_legacy_qty: f64,
    pub total_counted: f64,
    pub difference: f64,
    pub totals_equal: bool,
    pub status_counts: StatusCounts,
    pub appended_rows: usize,
    pub remainder_groups: usize,
    pub groups: Vec<Group>,
}

#[derive(Default, Serialize)]
pub(super) struct StatusCounts {
    pub matched: usize,
    pub qty_difference: usize,
    pub app_only: usize,
    pub legacy_only: usize,
}

#[derive(Clone, Serialize)]
pub(super) struct GroupName {
    pub site: String,
    pub pn: String,
    pub customer: String,
}

impl GroupName {
    fn key(&self) -> GroupKey {
        [&self.site, &self.pn, &self.customer].map(|s| key(s))
    }
}

#[derive(Serialize)]
pub(super) struct Group {
    #[serde(flatten)]
    pub name: GroupName,
    pub legacy_qty: f64,
    pub counted: f64,
    pub difference: f64,
    pub remainder: f64,
    pub status: Status,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Status {
    Match,
    QtyDifference,
    AppOnly,
    LegacyOnly,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Match => "Match",
            Self::QtyDifference => "Qty difference",
            Self::AppOnly => "app only",
            Self::LegacyOnly => "LEGACY only",
        }
    }
}

pub(super) struct UploadRow {
    pub journal: String,
    pub item: String,
    pub site: String,
    pub warehouse: String,
    pub batch: String,
    pub counted: f64,
}

type GroupKey = [String; 3];

struct Product {
    item: String,
    pn: String,
    customer: String,
}

struct Products {
    by_item: HashMap<String, Product>,
    by_group: HashMap<[String; 2], BTreeSet<String>>,
}

#[derive(Default)]
struct Sum {
    total: f64,
    correction: f64,
}

impl Sum {
    fn add(&mut self, n: f64) {
        let next = self.total + n;
        self.correction += if self.total.abs() >= n.abs() {
            (self.total - next) + n
        } else {
            (n - next) + self.total
        };
        self.total = next;
    }

    fn get(&self) -> f64 {
        self.total + self.correction
    }
}

struct WorkGroup {
    name: GroupName,
    lines: Vec<usize>,
    legacy: Option<LegacyGroup>,
}

#[derive(Default)]
struct LegacyGroup {
    qty: Sum,
    batches: BTreeMap<[String; 2], LegacyBatch>,
}

struct LegacyBatch {
    warehouse: String,
    batch: String,
    qty: Sum,
}

#[derive(Default)]
struct Journals {
    by_destination: HashMap<[String; 2], BTreeMap<String, String>>,
    all: BTreeMap<String, String>,
}

impl Journals {
    fn insert(&mut self, row: &UploadRow) {
        let journal = key(&row.journal);
        self.all
            .entry(journal.clone())
            .or_insert_with(|| row.journal.clone());
        self.by_destination
            .entry([key(&row.site), key(&row.warehouse)])
            .or_default()
            .entry(journal)
            .or_insert_with(|| row.journal.clone());
    }

    fn get(&self, site: &str, warehouse: &str) -> Option<&str> {
        let journals = self
            .by_destination
            .get(&[key(site), key(warehouse)])
            .unwrap_or(&self.all);
        (journals.len() == 1).then(|| journals.values().next().unwrap().as_str())
    }
}

fn read_products(inputs: &Inputs, errors: &mut Vec<Issue>) -> Products {
    let mut products = Products {
        by_item: HashMap::new(),
        by_group: HashMap::new(),
    };
    for table in inputs.tables(Role::Product) {
        for (row, [item, name, pn, customer]) in
            table.rows(["itemid", "name", "namealias", "custshortname"])
        {
            let [item, name, pn, customer] = [item, name, pn, customer].map(text);
            if item.is_empty() {
                if !name.is_empty() || !pn.is_empty() || !customer.is_empty() {
                    errors.push(row_error(table, row, "ITEMID wajib diisi di PRODUCT."));
                }
                continue;
            }
            let item_key = key(&item);
            let product_key = [key(&pn), key(&customer)];
            if let Some(previous) = products.by_item.get(&item_key)
                && product_key != [key(&previous.pn), key(&previous.customer)]
            {
                errors.push(row_error(
                    table,
                    row,
                    "Satu ITEMID di PRODUCT memiliki PN atau Customer yang berbeda.",
                ));
                continue;
            }
            if !pn.is_empty() && !customer.is_empty() {
                products
                    .by_group
                    .entry(product_key)
                    .or_default()
                    .insert(item_key.clone());
            }
            products
                .by_item
                .entry(item_key)
                .or_insert(Product { item, pn, customer });
        }
    }
    products
}

fn read_counting(
    inputs: &Inputs,
    products: &Products,
    groups: &mut BTreeMap<GroupKey, WorkGroup>,
    errors: &mut Vec<Issue>,
) -> (Vec<UploadRow>, Journals) {
    let mut lines = Vec::new();
    let mut journals = Journals::default();
    for table in inputs.tables(Role::Counting) {
        for (row, cells) in table.rows([
            "journal",
            "itemnumber",
            "site",
            "warehouse",
            "batchnumber",
            "pn",
            "custshortname",
            "customername",
        ]) {
            let [
                journal,
                item,
                site,
                warehouse,
                batch,
                own_pn,
                short_name,
                customer_name,
            ] = cells.map(text);
            let required = [&journal, &item, &site, &warehouse];
            // Baris total tanpa label: hanya kolom angka yang terisi.
            if required.iter().all(|value| value.is_empty()) {
                continue;
            }
            if required.iter().any(|value| value.is_empty()) {
                errors.push(row_error(
                    table,
                    row,
                    "Journal, Item number, Site, dan Warehouse wajib diisi.",
                ));
                continue;
            }
            let own_customer = if short_name.is_empty() {
                customer_name
            } else {
                short_name
            };
            // PRODUCT diutamakan; PN dan Customer yang diisi tim di COUNTING menjadi cadangan.
            let (pn, customer) = match products.by_item.get(&key(&item)) {
                Some(product) if !product.pn.is_empty() && !product.customer.is_empty() => {
                    (product.pn.clone(), product.customer.clone())
                }
                _ if !own_pn.is_empty() && !own_customer.is_empty() => (own_pn, own_customer),
                Some(_) => {
                    errors.push(row_error(
                        table,
                        row,
                        "Lengkapi NAMEALIAS dan CUSTSHORTNAME untuk item ini di PRODUCT.",
                    ));
                    continue;
                }
                None => {
                    errors.push(row_error(
                        table,
                        row,
                        "Item number belum ditemukan di PRODUCT.",
                    ));
                    continue;
                }
            };
            let name = GroupName {
                site: site.clone(),
                pn,
                customer,
            };
            groups
                .entry(name.key())
                .or_insert_with(|| WorkGroup {
                    name,
                    lines: Vec::new(),
                    legacy: None,
                })
                .lines
                .push(lines.len());
            let line = UploadRow {
                journal,
                item,
                site,
                warehouse,
                batch,
                counted: 0.0,
            };
            journals.insert(&line);
            lines.push(line);
        }
    }
    (lines, journals)
}

fn read_legacy(
    inputs: &Inputs,
    settings: &Settings,
    groups: &mut BTreeMap<GroupKey, WorkGroup>,
    errors: &mut Vec<Issue>,
) -> Result<(), String> {
    let warehouses: HashMap<_, _> = settings
        .warehouses
        .iter()
        .map(|(code, dest)| (key(code), dest))
        .collect();
    if warehouses.len() != settings.warehouses.len() {
        return Err("Masukkan satu pemetaan untuk setiap kode Warehouse LEGACY.".into());
    }
    let mut found_period = false;
    for table in inputs.tables(Role::Legacy) {
        for (row, [period, pn, customer, warehouse, qty, batch, lot, pack]) in table.rows([
            "period",
            "partnumber",
            "custid",
            "warehouse",
            "qty",
            "batch_number",
            "lotnumber",
            "packno",
        ]) {
            let period = text(period);
            if period.is_empty() {
                // Baris total tanpa label: hanya Qty yang terisi.
                if [pn, customer, warehouse, batch, lot, pack]
                    .into_iter()
                    .all(blank)
                {
                    continue;
                }
                errors.push(row_error(table, row, "Period wajib diisi di LEGACY."));
                continue;
            }
            if period != settings.period.trim() {
                continue;
            }
            found_period = true;
            let [pn, customer, warehouse, mut batch] = [pn, customer, warehouse, batch].map(text);
            if [&pn, &customer, &warehouse]
                .into_iter()
                .any(String::is_empty)
            {
                errors.push(row_error(
                    table,
                    row,
                    "Part Number, CustID, dan Warehouse wajib diisi di LEGACY.",
                ));
                continue;
            }
            let Some(qty) = number(qty) else {
                errors.push(row_error(table, row, "Qty LEGACY harus berupa angka."));
                continue;
            };
            if batch.is_empty() {
                let [lot, pack] = [lot, pack].map(text);
                if lot.is_empty() || pack.is_empty() {
                    errors.push(row_error(
                        table,
                        row,
                        "Isi BATCH_NUMBER atau lengkapi Lot Number dan PackNo.",
                    ));
                    continue;
                }
                batch = format!("{lot}_{pack}");
            }
            let Some(dest) = warehouses
                .get(&key(&warehouse))
                .filter(|dest| !dest.site.trim().is_empty() && !dest.warehouse.trim().is_empty())
            else {
                return Err(
                    "Lengkapi Site dan Warehouse app untuk semua Warehouse LEGACY pada periode ini."
                        .into(),
                );
            };
            let name = GroupName {
                site: dest.site.trim().into(),
                pn,
                customer,
            };
            let group = groups
                .entry(name.key())
                .or_insert_with(|| WorkGroup {
                    name,
                    lines: Vec::new(),
                    legacy: None,
                })
                .legacy
                .get_or_insert_with(LegacyGroup::default);
            group.qty.add(qty);
            let warehouse = dest.warehouse.trim().to_owned();
            group
                .batches
                .entry([key(&warehouse), key(&batch)])
                .or_insert_with(|| LegacyBatch {
                    warehouse,
                    batch,
                    qty: Sum::default(),
                })
                .qty
                .add(qty);
        }
    }
    if !found_period && errors.is_empty() {
        return Err("Pilih period yang tersedia di LEGACY.".into());
    }
    Ok(())
}

fn read_on_hand(inputs: &Inputs, errors: &mut Vec<Issue>) -> HashMap<[String; 2], Sum> {
    let mut totals = HashMap::<_, Sum>::new();
    for table in inputs.tables(Role::OnHand) {
        for (row, [item, batch, qty]) in table.rows(["itemnumber", "batchnumber", "on-hand"]) {
            let item = text(item);
            if item.is_empty() && blank(batch) {
                continue;
            } else if item.is_empty() {
                errors.push(row_error(table, row, "Item number wajib diisi di On-hand."));
            } else if let Some(qty) = number(qty).or_else(|| blank(qty).then_some(0.0)) {
                totals
                    .entry([key(&item), key(&text(batch))])
                    .or_default()
                    .add(qty);
            } else {
                errors.push(row_error(table, row, "On-hand harus berupa angka."));
            }
        }
    }
    totals
}

fn read_usages(inputs: &Inputs, errors: &mut Vec<Issue>) -> HashMap<[String; 3], Sum> {
    let mut totals = HashMap::<_, Sum>::new();
    for table in inputs.tables(Role::NextUsages) {
        // Unduhan Inventory Transaction report punya kolom Direction. Hanya baris Issue yang dipakai;
        // unduhan Direction All juga berisi Receipt.
        let directional = table.has("direction");
        let (mut issue_rows, mut other_rows) = (0, 0);
        for (row, [site, item, batch, qty, direction]) in table.rows([
            "inventsiteid",
            "itemid",
            "inventbatchid",
            "qty",
            "direction",
        ]) {
            if directional {
                let direction = key(&text(direction));
                if direction == "issue" {
                    issue_rows += 1;
                } else {
                    if !direction.is_empty() {
                        other_rows += 1;
                    }
                    continue;
                }
            }
            let [site, item, batch] = [site, item, batch].map(text);
            if site.is_empty() && item.is_empty() && batch.is_empty() {
                continue;
            } else if site.is_empty() || item.is_empty() {
                errors.push(row_error(
                    table,
                    row,
                    "Site (INVENTSITEID) dan ITEMID wajib diisi di NEXT_USAGES.",
                ));
            } else if let Some(qty) = number(qty) {
                totals
                    .entry([key(&site), key(&item), key(&batch)])
                    .or_default()
                    .add(qty.abs());
            } else {
                errors.push(row_error(table, row, "QTY NEXT_USAGES harus berupa angka."));
            }
        }
        if issue_rows == 0 && other_rows > 0 {
            errors.push(row_error(
                table,
                table.header_row,
                "NEXT_USAGES tidak berisi baris Issue. Unduh lagi Inventory Transaction report dengan Direction Issue atau All.",
            ));
        }
    }
    totals
}

struct Capacity {
    batch: String,
    endqty: f64,
    next_usage: f64,
}

struct Allocation {
    gap: Sum,
    counted: Vec<f64>,
}

impl Allocation {
    fn assign(&mut self, index: usize, available: f64) -> f64 {
        let assigned = available.max(0.0).min(self.gap.get().max(0.0));
        self.counted[index] += assigned;
        self.gap.add(-assigned);
        assigned
    }
}

fn exact_batch(
    lines: &[Capacity],
    mut batches: HashMap<&str, Sum>,
    mut allocation: Allocation,
) -> Allocation {
    for (index, line) in lines.iter().enumerate() {
        if let Some(batch) = batches.get_mut(line.batch.as_str()) {
            let assigned = allocation.assign(index, batch.get());
            batch.add(-assigned);
        }
    }
    allocation
}

fn endqty(lines: &[Capacity], order: EndqtyOrder, mut allocation: Allocation) -> Allocation {
    let mut indices: Vec<usize> = (0..lines.len()).collect();
    if order == EndqtyOrder::Priority {
        indices.sort_by(|&a, &b| {
            let (x, y) = (&lines[a], &lines[b]);
            match (x.next_usage > 0.0, y.next_usage > 0.0) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                (true, true) => y.next_usage.total_cmp(&x.next_usage),
                (false, false) => x.endqty.total_cmp(&y.endqty),
            }
            .then(a.cmp(&b))
        });
    }
    for index in indices {
        allocation.assign(index, lines[index].endqty - allocation.counted[index]);
    }
    allocation
}

fn next_usage(lines: &[Capacity], mut allocation: Allocation) -> Allocation {
    for (index, line) in lines.iter().enumerate() {
        allocation.assign(index, line.next_usage);
    }
    allocation
}

const TOTAL_ERROR: &str = "Total Qty terlalu besar. Periksa angka pada file Excel.";

fn allocate(
    group: &WorkGroup,
    legacy: &LegacyGroup,
    lines: &mut [UploadRow],
    on_hand: &HashMap<[String; 2], Sum>,
    usages: &HashMap<[String; 3], Sum>,
    steps: &Steps,
) -> Result<(f64, f64), String> {
    let capacity: Vec<_> = group
        .lines
        .iter()
        .map(|&index| {
            let line = &lines[index];
            let batch = key(&line.batch);
            let item = key(&line.item);
            let endqty = on_hand
                .get(&[item.clone(), batch.clone()])
                .map_or(0.0, Sum::get);
            let next_usage = usages
                .get(&[key(&line.site), item, batch.clone()])
                .map_or(0.0, Sum::get);
            Capacity {
                batch,
                endqty,
                next_usage,
            }
        })
        .collect();
    let mut gap = Sum::default();
    gap.add(legacy.qty.get().max(0.0));
    let mut allocation = Allocation {
        gap,
        counted: vec![0.0; capacity.len()],
    };
    if steps.exact_batch {
        let mut exact = HashMap::<_, Sum>::new();
        for ([_, batch], quantity) in &legacy.batches {
            exact
                .entry(batch.as_str())
                .or_default()
                .add(quantity.qty.get());
        }
        if exact.values().any(|qty| !qty.get().is_finite()) {
            return Err(TOTAL_ERROR.into());
        }
        allocation = exact_batch(&capacity, exact, allocation);
    }
    if steps.endqty {
        allocation = endqty(&capacity, steps.endqty_order, allocation);
    }
    if steps.next_usage {
        allocation = next_usage(&capacity, allocation);
    }
    let mut counted = Sum::default();
    for (&index, value) in group.lines.iter().zip(allocation.counted) {
        lines[index].counted = value;
        counted.add(value);
    }
    let gap = legacy.qty.get() - counted.get();
    let mut remainder = 0.0;
    if steps.remainder_last
        && gap > 0.0
        && let Some(&index) = group.lines.last()
    {
        let line = &mut lines[index];
        let previous = line.counted;
        line.counted += gap;
        counted.add(line.counted - previous);
        remainder = gap;
    }
    Ok((counted.get(), remainder))
}

fn legacy_only(
    group: &WorkGroup,
    legacy: &LegacyGroup,
    products: &Products,
    journals: &Journals,
) -> Result<Vec<UploadRow>, &'static str> {
    let items = products
        .by_group
        .get(&[key(&group.name.pn), key(&group.name.customer)])
        .ok_or("Item number belum ditemukan di PRODUCT untuk PN dan Customer ini.")?;
    if items.len() != 1 {
        return Err("Ada lebih dari satu Item number di PRODUCT untuk PN dan Customer ini.");
    }
    let item = &products.by_item[items.first().unwrap()].item;
    legacy.batches.values().map(|batch| {
        let journal = journals.get(&group.name.site, &batch.warehouse)
            .ok_or("Journal app untuk Site dan Warehouse tujuan tidak bisa ditentukan. Periksa jurnal pada ekspor app.")?;
        Ok(UploadRow {
            journal: journal.into(),
            item: item.clone(),
            site: group.name.site.clone(),
            warehouse: batch.warehouse.clone(),
            batch: batch.batch.clone(),
            counted: batch.qty.get(),
        })
    }).collect()
}

fn difference(legacy: f64, counted: f64) -> f64 {
    let diff = legacy - counted;
    if diff.abs() <= 8.0 * f64::EPSILON * legacy.abs().max(counted.abs()) {
        0.0
    } else {
        diff
    }
}

pub(super) fn run(inputs: &Inputs, settings: Settings) -> Result<Outcome, String> {
    if !inputs.missing().is_empty() {
        return Err(
            "Unggah tabel Counting app, LEGACY, PRODUCT, dan On-hand terlebih dahulu.".into(),
        );
    }
    let mut errors = Vec::new();
    let products = read_products(inputs, &mut errors);
    let mut groups = BTreeMap::new();
    let (mut lines, journals) = read_counting(inputs, &products, &mut groups, &mut errors);
    read_legacy(inputs, &settings, &mut groups, &mut errors)?;
    let on_hand = read_on_hand(inputs, &mut errors);
    let usages = read_usages(inputs, &mut errors);
    if !errors.is_empty() {
        return Ok(Outcome::RowErrors { errors });
    }
    if on_hand
        .values()
        .chain(usages.values())
        .any(|qty| !qty.get().is_finite())
    {
        return Err(TOTAL_ERROR.into());
    }

    let mut recon = Vec::new();
    let mut appended = Vec::new();
    let mut total_legacy = Sum::default();
    let mut total_counted = Sum::default();
    let mut status_counts = StatusCounts::default();
    let mut remainder_groups = 0;
    for group in groups.into_values() {
        let (legacy_qty, counted, remainder, status) = if let Some(legacy) = &group.legacy {
            let qty = legacy.qty.get();
            if !qty.is_finite()
                || legacy
                    .batches
                    .values()
                    .any(|batch| !batch.qty.get().is_finite())
            {
                return Err(TOTAL_ERROR.into());
            }
            if group.lines.is_empty() {
                let mut counted = Sum::default();
                match legacy_only(&group, legacy, &products, &journals) {
                    Ok(rows) => {
                        for row in &rows {
                            counted.add(row.counted);
                        }
                        appended.extend(rows);
                    }
                    Err(message) => errors.push(Issue::Group {
                        group: group.name.clone(),
                        message,
                    }),
                }
                status_counts.legacy_only += 1;
                (qty, counted.get(), 0.0, Status::LegacyOnly)
            } else {
                let (counted, remainder) = allocate(
                    &group,
                    legacy,
                    &mut lines,
                    &on_hand,
                    &usages,
                    &settings.steps,
                )?;
                let status = if difference(qty, counted) == 0.0 {
                    status_counts.matched += 1;
                    Status::Match
                } else {
                    status_counts.qty_difference += 1;
                    Status::QtyDifference
                };
                (qty, counted, remainder, status)
            }
        } else {
            status_counts.app_only += 1;
            (0.0, 0.0, 0.0, Status::AppOnly)
        };
        let difference = difference(legacy_qty, counted);
        if !counted.is_finite() || !difference.is_finite() {
            return Err(TOTAL_ERROR.into());
        }
        total_legacy.add(legacy_qty);
        total_counted.add(counted);
        remainder_groups += usize::from(remainder > 0.0);
        recon.push(Group {
            name: group.name,
            legacy_qty,
            counted,
            difference,
            remainder,
            status,
        });
    }
    let total_legacy_qty = total_legacy.get();
    let total_counted = total_counted.get();
    let difference = difference(total_legacy_qty, total_counted);
    if !total_legacy_qty.is_finite() || !total_counted.is_finite() || !difference.is_finite() {
        return Err(TOTAL_ERROR.into());
    }
    let summary = Summary {
        total_legacy_qty,
        total_counted,
        difference,
        totals_equal: difference == 0.0,
        status_counts,
        appended_rows: appended.len(),
        remainder_groups,
        groups: recon,
    };
    let upload = xlsx::upload(&lines, &appended)?;
    let recon = xlsx::recon(&summary)?;
    Ok(Outcome::Complete(Box::new(Complete {
        summary,
        errors,
        upload,
        recon,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endqty_priority_fills_next_usage_first_then_smallest_endqty() {
        let lines = [(5.0, 0.0), (2.0, 0.0), (4.0, 1.0), (3.0, 7.0), (1.0, 0.0)].map(
            |(endqty, next_usage)| Capacity {
                batch: String::new(),
                endqty,
                next_usage,
            },
        );
        let allocate = |order, gap_qty| {
            let mut gap = Sum::default();
            gap.add(gap_qty);
            endqty(
                &lines,
                order,
                Allocation {
                    gap,
                    counted: vec![0.0; lines.len()],
                },
            )
            .counted
        };
        // Next Usage 7 lalu 1, kemudian ENDQTY 1, 2, 5.
        assert_eq!(
            allocate(EndqtyOrder::Priority, 9.0),
            [0.0, 1.0, 4.0, 3.0, 1.0]
        );
        assert_eq!(allocate(EndqtyOrder::Sheet, 9.0), [5.0, 2.0, 2.0, 0.0, 0.0]);
    }

    #[test]
    fn exact_batch_caps_at_gap_and_consumes_each_legacy_batch_once() {
        let lines = ["same", "same", "other"].map(|batch| Capacity {
            batch: batch.into(),
            endqty: 0.0,
            next_usage: 0.0,
        });
        let sums = [("same", 3.0), ("other", 5.0)].map(|(batch, qty)| {
            let mut sum = Sum::default();
            sum.add(qty);
            (batch, sum)
        });
        let mut gap = Sum::default();
        gap.add(4.0);
        let result = exact_batch(
            &lines,
            HashMap::from(sums),
            Allocation {
                gap,
                counted: vec![0.0; 3],
            },
        );
        assert_eq!(result.counted, [3.0, 0.0, 1.0]);
        assert_eq!(result.gap.get(), 0.0);
    }

    #[test]
    fn remainder_is_applied_after_next_usage_to_the_last_group_line() {
        let name = GroupName {
            site: "S".into(),
            pn: "PN".into(),
            customer: "C".into(),
        };
        let mut legacy = LegacyGroup::default();
        legacy.qty.add(12.0);
        let mut batch_qty = Sum::default();
        batch_qty.add(2.0);
        legacy.batches.insert(
            ["w".into(), "same".into()],
            LegacyBatch {
                warehouse: "W".into(),
                batch: "SAME".into(),
                qty: batch_qty,
            },
        );
        let group = WorkGroup {
            name,
            lines: vec![0, 2],
            legacy: None,
        };
        let mut capacity = Sum::default();
        capacity.add(3.0);
        let on_hand = HashMap::from([(["i".into(), "same".into()], capacity)]);
        let mut usage = Sum::default();
        usage.add(4.0);
        let usages = HashMap::from([(["s".into(), "i".into(), "same".into()], usage)]);

        for (enabled, expected) in [(true, (12.0, 5.0)), (false, (7.0, 0.0))] {
            let mut lines = ["SAME", "UNRELATED", "LAST", "AFTER"].map(|batch| UploadRow {
                journal: "J".into(),
                item: "I".into(),
                site: "S".into(),
                warehouse: "W".into(),
                batch: batch.into(),
                counted: 0.0,
            });
            let steps = Steps {
                remainder_last: enabled,
                ..Steps::default()
            };
            let result = allocate(&group, &legacy, &mut lines, &on_hand, &usages, &steps).unwrap();
            assert_eq!(result, expected);
            assert_eq!(lines.map(|line| line.counted), [7.0, 0.0, expected.1, 0.0]);
        }
    }
}
