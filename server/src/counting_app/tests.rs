use super::*;
use axum::{body::Body, http::Request};
use calamine::{Data, DataType, Reader, Xlsx};
use http_body_util::BodyExt;
use rust_xlsxwriter::{Workbook, Worksheet};
use serde_json::{Value, json};
use std::io::{Cursor, Read};
use tower::ServiceExt;
use zip::ZipArchive;

fn strings(sheet: &mut Worksheet, row: u32, values: &[&str]) {
    sheet.write_row(row, 0, values.iter().copied()).unwrap();
}

type Fixture = fn(&mut Workbook);
const TABLES: [Fixture; 6] = [counting, legacy, product, on_hand, usages, receipts];

fn workbook(tables: &[Fixture]) -> Vec<u8> {
    let mut workbook = Workbook::new();
    for table in tables {
        table(&mut workbook);
    }
    workbook.save_to_buffer().unwrap()
}

fn counting(workbook: &mut Workbook) {
    let sheet = workbook.add_worksheet().set_name("Nama bebas 1").unwrap();
    strings(
        sheet,
        0,
        &[
            "JOURNAL",
            "  Item   number ",
            "Site",
            "Warehouse",
            "Location",
            "batch number",
            " Counted ",
            "On-hand",
        ],
    );
    for (index, (item, site, warehouse, batch)) in [
        (" I-01 ", "S-A", "W-1", "B-START"),
        ("I-02", "s-a", "W-1", "LOT-1_7"),
        ("I-01", "S-A", "W-1", "B-USE"),
        ("I-01", "S-A", "W-1", "B-LAST"),
        ("I-D", "S-A", "W-1", "ZERO"),
        ("I-01", "S-B", "W-2", "LOT-1_7"),
        ("I-G", "S-A", "W-1", "GAP"),
    ]
    .into_iter()
    .enumerate()
    {
        let row = index as u32 + 1;
        strings(sheet, row, &["J-U", item, site, warehouse, "L-01", batch]);
        sheet.write_number(row, 6, 900).unwrap();
        sheet.write_number(row, 7, 800).unwrap();
    }
}

fn legacy(workbook: &mut Workbook) {
    let sheet = workbook.add_worksheet().set_name("Nama bebas 2").unwrap();
    strings(
        sheet,
        0,
        &[
            "Period",
            "Code",
            "Part Number",
            "Keterangan",
            "CustID",
            "Lot Number",
            "PackNo",
            "BATCH_NUMBER",
            "Tanggal",
            "Satuan",
            "Qty",
            "KodeLain",
            "Warehouse",
            "Status",
        ],
    );
    for (index, (period, pn, cust, batch, qty)) in [
        (202607, " pn-a ", "Cust-A", "", 4),
        (202607, "PN-A", "cust-a ", "lot-1_7", 3),
        (202607, "PN-A", "Cust-A", "OTHER", 9),
        (202607, "PN-GAP", "Cust-A", "OTHER", 10),
        (202607, "PN-NEW", "Cust-A", "B-N1", 2),
        (202607, "PN-NEW", "Cust-A", "b-n1", 1),
        (202607, "PN-NEW", "Cust-A", "B-N2", 1),
        (202607, "PN-AMB", "Cust-A", "B-A", 2),
        (202607, "PN-MISSING", "Cust-A", "B-M", 1),
        (202606, "PN-A", "Cust-A", "OTHER", 2),
    ]
    .into_iter()
    .enumerate()
    {
        let row = index as u32 + 1;
        sheet.write_number(row, 0, period).unwrap();
        sheet
            .write_row(row, 2, [pn, "Uji", cust, "LOT-1", "7", batch])
            .unwrap();
        sheet.write_number(row, 9, 1000).unwrap();
        sheet.write_number(row, 10, qty).unwrap();
        sheet
            .write_string(row, 12, if period == 202607 { " w-1 " } else { "ALT" })
            .unwrap();
    }
}

fn product(workbook: &mut Workbook) {
    write_product(
        workbook,
        "Nama bebas 3",
        &[
            "ITEMID",
            "NAME",
            "DESCRIPTION",
            "NAMEALIAS",
            "EXTRA1",
            "CUSTSHORTNAME",
            "EXTRA2",
            "EXTRA3",
        ],
    );
}

/// Unduhan Released Products report di portal laporan ERP: PRODUCTNAME menggantikan NAME.
fn monitoring_product(workbook: &mut Workbook) {
    write_product(
        workbook,
        "Products",
        &[
            "ITEMID",
            "PRODUCTNAME",
            "PRODUCTDESCR",
            "NAMEALIAS",
            "CUSTACCOUNT",
            "CUSTSHORTNAME",
            "FINDIM",
            "ITEMGROUP",
        ],
    );
}

fn write_product(workbook: &mut Workbook, name: &str, headers: &[&str]) {
    let sheet = workbook.add_worksheet().set_name(name).unwrap();
    strings(sheet, 0, headers);
    for (index, (item, pn)) in [
        ("I-01", "PN-A"),
        ("I-02", "PN-A"),
        ("I-D", "PN-ONLY"),
        ("I-G", "PN-GAP"),
        ("I-N", "PN-NEW"),
        ("I-Z1", "PN-AMB"),
        ("I-Z2", "PN-AMB"),
    ]
    .into_iter()
    .enumerate()
    {
        strings(
            sheet,
            index as u32 + 1,
            &[item, "Nama barang uji", "Uji", pn, "123", "Cust-A", "Uji"],
        );
    }
}

const ON_HAND: [(&str, &str, &str, &str, i32); 4] = [
    ("I-01", "S-A", "W-1", "B-START", 2),
    ("i-01", "S-OTHER", "W-OTHER", "b-start", 3),
    ("I-02", "S-A", "W-1", "LOT-1_7", 8),
    ("I-WRONG", "S-A", "W-1", "B-LAST", 900),
];

fn on_hand(workbook: &mut Workbook) {
    write_on_hand(workbook, &ON_HAND);
}

/// ENDQTY cukup besar sehingga baris saling berebut sisa qty LEGACY.
fn on_hand_ample(workbook: &mut Workbook) {
    let mut rows = ON_HAND.to_vec();
    rows.extend([
        ("I-01", "S-A", "W-1", "B-USE", 10),
        ("I-01", "S-A", "W-1", "B-LAST", 10),
    ]);
    write_on_hand(workbook, &rows);
}

fn write_on_hand(workbook: &mut Workbook, rows: &[(&str, &str, &str, &str, i32)]) {
    let sheet = workbook.add_worksheet().set_name("Nama bebas 4").unwrap();
    strings(sheet, 0, &["Judul laporan uji"]);
    strings(
        sheet,
        1,
        &[
            "Item number",
            "Product name",
            "Site",
            "Warehouse",
            "Location",
            "Batch number",
            "On-Hand",
        ],
    );
    for (index, &(item, site, warehouse, batch, qty)) in rows.iter().enumerate() {
        let row = index as u32 + 2;
        strings(
            sheet,
            row,
            &[item, "Barang uji", site, warehouse, "L-02", batch],
        );
        sheet.write_number(row, 6, qty).unwrap();
    }
}

fn movement(workbook: &mut Workbook, name: &str, status: &str) {
    let sheet = workbook.add_worksheet().set_name(name).unwrap();
    strings(
        sheet,
        0,
        &[
            "INVENTSITEID",
            "INVENTLOCATIONID",
            "WMSLOCATIONID",
            "ITEMID",
            "PRODUCTNAME",
            "INVENTBATCHID",
            "QTY",
            "REFERENCEID",
            "REFERENCETYPE",
            status,
            "DATEPHYSICAL",
            "DATEFINANCIAL",
        ],
    );
    for (index, (site, batch, qty)) in [
        ("S-A", "B-USE", -2),
        ("s-a", "b-use", -3),
        ("S-B", "B-USE", -20),
        ("S-A", "B-LAST", -6),
    ]
    .into_iter()
    .enumerate()
    {
        let row = index as u32 + 1;
        strings(sheet, row, &[site, "W-1", "L-01", "I-01", "Uji", batch]);
        sheet.write_number(row, 6, qty).unwrap();
    }
}

fn usages(workbook: &mut Workbook) {
    movement(workbook, "Nama bebas 5", "ISSUESTATUS");
}

fn receipts(workbook: &mut Workbook) {
    movement(workbook, "Nama bebas 6", "RECEIPTSTATUS");
}

/// Unduhan Inventory Transaction report di portal laporan ERP dengan Direction All: transaksi Issue
/// sama dengan `usages`, ditambah Receipt yang harus dilewati.
fn monitoring_transactions(workbook: &mut Workbook) {
    write_transactions(
        workbook,
        &[
            ("S-A", "B-USE", -2, "Issue", "Sold"),
            ("s-a", "b-use", -3, " issue ", "Deducted"),
            ("S-B", "B-USE", -20, "Issue", "Sold"),
            ("S-A", "B-LAST", -6, "Issue", "Sold"),
            ("S-A", "B-LAST", 50, "Receipt", "Purchased"),
            ("S-A", "B-START", 40, "Receipt", "Received"),
        ],
    );
}

/// Unduhan yang keliru memakai Direction Receipt.
fn monitoring_receipts(workbook: &mut Workbook) {
    write_transactions(workbook, &[("S-A", "B-LAST", 50, "Receipt", "Purchased")]);
}

fn write_transactions(workbook: &mut Workbook, rows: &[(&str, &str, i32, &str, &str)]) {
    let sheet = workbook.add_worksheet().set_name("Data").unwrap();
    strings(
        sheet,
        0,
        &[
            "Site",
            "Warehouse",
            "Location",
            "ItemID",
            "ProductName",
            "BatchNumber",
            "Qty",
            "Direction",
            "Status",
        ],
    );
    for (index, &(site, batch, qty, direction, status)) in rows.iter().enumerate() {
        let row = index as u32 + 1;
        strings(sheet, row, &[site, "W-1", "L-01", "I-01", "Uji", batch]);
        sheet.write_number(row, 6, qty).unwrap();
        sheet.write_row(row, 7, [direction, status]).unwrap();
    }
}

/// Unduhan Stock Onhand report di portal laporan ERP: stok hari ini, bukan ENDQTY per tanggal counting,
/// jadi tidak dikenali sebagai tabel apa pun.
fn monitoring_on_hand(workbook: &mut Workbook) {
    let sheet = workbook.add_worksheet().set_name("Data").unwrap();
    strings(
        sheet,
        0,
        &[
            "Site",
            "Warehouse",
            "ItemGroup",
            "ItemID",
            "ProductName",
            "NameAlias",
            "CustAccount",
            "CustAlias",
            "BatchNumber",
            "PhysicalInvent",
            "AvailPhysical",
        ],
    );
    strings(
        sheet,
        1,
        &[
            "S-A", "W-1", "INV-FING", "I-01", "Uji", "PN-A", "123", "Cust-A", "B-START",
        ],
    );
    sheet.write_number(1, 9, 2).unwrap();
    sheet.write_number(1, 10, 2).unwrap();
}

fn input_file(tables: &[Fixture]) -> Arc<InputFile> {
    Arc::new(InputFile {
        name: "Sintetis.xlsx".into(),
        bytes: workbook(tables),
    })
}

fn settings(steps: Value) -> Value {
    json!({
        "period": "202607",
        "warehouses": { "W-1": { "site": "S-A", "warehouse": "W-1" } },
        "steps": steps,
    })
}

fn run(inputs: &input::Inputs, settings: Value) -> Value {
    let result = reconcile::run(inputs, serde_json::from_value(settings).unwrap()).unwrap();
    serde_json::to_value(result).unwrap()
}

fn download(result: &Value, kind: &str) -> Vec<u8> {
    STANDARD
        .decode(result[kind]["base64"].as_str().unwrap())
        .unwrap()
}

fn values(result: &Value) -> Vec<f64> {
    let output = download(result, "upload");
    let mut book = Xlsx::new(Cursor::new(output)).unwrap();
    let sheet = book.worksheet_range("Sheet1").unwrap();
    sheet
        .rows()
        .skip(1)
        .map(|row| row[5].as_f64().unwrap())
        .collect()
}

#[test]
fn detects_roles_by_headers_and_finds_period_and_warehouse_defaults() {
    let inputs = input::read(&[input_file(&TABLES)]).unwrap();
    let preview = serde_json::to_value(inputs.preview()).unwrap();
    let tables = preview["tables"].as_array().unwrap();
    let roles: Vec<_> = tables
        .iter()
        .map(|table| table["role"].as_str().unwrap())
        .collect();
    assert_eq!(
        roles,
        [
            "counting",
            "legacy",
            "product",
            "on_hand",
            "next_usages",
            "last_prod"
        ]
    );
    assert_eq!(tables[3]["header_row"], 2);
    assert_eq!(tables[3]["sheet"], "Nama bebas 4");
    assert_eq!(preview["missing"], json!([]));
    assert_eq!(preview["default_period"], "202607");
    assert_eq!(
        preview["periods"],
        json!([
            { "period": "202607", "warehouses": ["w-1"] },
            { "period": "202606", "warehouses": ["ALT"] },
        ])
    );
    assert_eq!(
        preview["warehouse_defaults"],
        json!({ "w-1": { "site": "S-A", "warehouse": "W-1" } })
    );
}

#[test]
fn allocates_once_across_item_numbers_then_appends_and_reconciles() {
    let inputs = input::read(&[input_file(&TABLES)]).unwrap();
    let result = run(&inputs, settings(json!({ "remainder_last": false })));
    assert_eq!(result["status"], "complete");
    assert_eq!(
        values(&result),
        [5.0, 8.0, 3.0, 0.0, 0.0, 0.0, 0.0, 3.0, 1.0]
    );
    let summary = &result["summary"];
    assert_eq!(summary["total_legacy_qty"], 33.0);
    assert_eq!(summary["total_counted"], 20.0);
    assert_eq!(summary["difference"], 13.0);
    assert_eq!(summary["totals_equal"], false);
    assert_eq!(summary["appended_rows"], 2);
    assert_eq!(summary["remainder_groups"], 0);
    assert_eq!(
        summary["status_counts"],
        json!({
            "matched": 1, "qty_difference": 1, "app_only": 2, "legacy_only": 3,
        })
    );
    let groups = summary["groups"].as_array().unwrap();
    assert_eq!(
        groups[0],
        json!({
            "site": "S-A", "pn": "PN-A", "customer": "Cust-A", "legacy_qty": 16.0,
            "counted": 16.0, "difference": 0.0, "status": "match", "remainder": 0.0,
        })
    );
    let errors = result["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0]["group"]["pn"], "PN-AMB");
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("lebih dari satu")
    );
    assert_eq!(errors[1]["group"]["pn"], "PN-MISSING");

    let bytes = download(&result, "upload");
    let mut upload = Xlsx::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(upload.sheet_names(), ["Sheet1"]);
    let sheet = upload.worksheet_range("Sheet1").unwrap();
    assert_eq!(sheet.get_size(), (10, 6));
    assert_eq!(
        sheet
            .rows()
            .next()
            .unwrap()
            .iter()
            .map(Data::to_string)
            .collect::<Vec<_>>(),
        [
            "Journal",
            "Item number",
            "Site",
            "Warehouse",
            "Batch number",
            "Counted"
        ]
    );
    assert_eq!(sheet.get_value((1, 1)).unwrap().to_string(), "I-01");
    assert_eq!(sheet.get_value((1, 4)).unwrap().to_string(), "B-START");
    assert!(matches!(sheet.get_value((5, 5)), Some(Data::Float(0.0))));
    let added = sheet.rows().nth(8).unwrap();
    assert_eq!(
        added.iter().map(Data::to_string).collect::<Vec<_>>(),
        ["J-U", "I-N", "S-A", "W-1", "B-N1", "3"]
    );
    let mut zip = ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(xml.contains("r=\"F9\" s=\"1\""));
    assert!(!xml.contains("r=\"F8\" s="));

    let mut recon = Xlsx::new(Cursor::new(download(&result, "recon"))).unwrap();
    assert_eq!(recon.sheet_names(), ["Recon"]);
    let sheet = recon.worksheet_range("Recon").unwrap();
    assert_eq!(sheet.get_size(), (13, 8));
    for (row, total, status, group_count) in [
        (0, Some(20.0), "Match", 1.0),
        (1, Some(33.0), "Qty difference", 1.0),
        (2, Some(13.0), "app only", 2.0),
        (3, Some(0.0), "LEGACY only", 3.0),
    ] {
        assert_eq!(sheet.get_value((row, 1)).and_then(Data::as_f64), total);
        assert_eq!(sheet.get_value((row, 3)).unwrap().to_string(), status);
        assert_eq!(
            sheet.get_value((row, 4)).unwrap().as_f64(),
            Some(group_count)
        );
    }
    assert_eq!(sheet.get_value((6, 6)).unwrap().to_string(), "Match");
    assert_eq!(
        sheet.get_value((8, 6)).unwrap().to_string(),
        "Qty difference"
    );
    assert_eq!(sheet.get_value((8, 5)).unwrap().as_f64(), Some(10.0));
    assert_eq!(sheet.get_value((11, 6)).unwrap().to_string(), "app only");
}

#[test]
fn closes_positive_gaps_on_each_groups_last_sheet_row_and_exports_the_remainder() {
    let inputs = input::read(&[input_file(&[counting, legacy, product, on_hand])]).unwrap();
    let result = run(&inputs, settings(json!({})));
    assert_eq!(
        values(&result),
        [5.0, 8.0, 0.0, 3.0, 0.0, 0.0, 10.0, 3.0, 1.0]
    );
    let summary = &result["summary"];
    assert_eq!(summary["remainder_groups"], 2);
    assert_eq!(summary["total_counted"], 30.0);
    assert_eq!(summary["difference"], 3.0);
    assert_eq!(summary["status_counts"]["matched"], 2);
    assert_eq!(summary["status_counts"]["qty_difference"], 0);
    for group in summary["groups"].as_array().unwrap() {
        let remainder = match (
            group["pn"].as_str().unwrap(),
            group["site"].as_str().unwrap(),
        ) {
            ("PN-A", "S-A") => 3.0,
            ("PN-GAP", "S-A") => 10.0,
            _ => 0.0,
        };
        assert_eq!(group["remainder"], remainder);
        if remainder > 0.0 {
            assert_eq!(group["counted"], group["legacy_qty"]);
            assert_eq!(group["difference"], 0.0);
            assert_eq!(group["status"], "match");
        }
    }

    let bytes = download(&result, "recon");
    let mut recon = Xlsx::new(Cursor::new(&bytes)).unwrap();
    let sheet = recon.worksheet_range("Recon").unwrap();
    assert_eq!(
        sheet.get_value((3, 0)).and_then(Data::get_string),
        Some("Grup dengan sisa")
    );
    assert_eq!(sheet.get_value((3, 1)).and_then(Data::as_f64), Some(2.0));
    assert_eq!(
        sheet.get_value((5, 7)).and_then(Data::get_string),
        Some("Sisa ke baris terakhir")
    );
    assert_eq!(sheet.get_value((6, 7)).and_then(Data::as_f64), Some(3.0));
    assert_eq!(sheet.get_value((8, 7)).and_then(Data::as_f64), Some(10.0));
    let mut zip = ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(xml.contains(r#"<autoFilter ref="A6:H13""#));
}

#[test]
fn each_step_can_run_alone_or_be_disabled() {
    let inputs = input::read(&[input_file(&TABLES)]).unwrap();
    for (exact, end, next, remainder, expected, difference) in [
        (true, false, false, false, [0.0, 7.0, 0.0, 0.0], 22.0),
        (false, true, false, false, [5.0, 8.0, 0.0, 0.0], 16.0),
        (false, false, true, false, [0.0, 0.0, 5.0, 6.0], 18.0),
        (false, false, false, true, [0.0, 0.0, 0.0, 16.0], 3.0),
        (false, false, false, false, [0.0, 0.0, 0.0, 0.0], 29.0),
    ] {
        let result = run(
            &inputs,
            settings(json!({
                "exact_batch": exact, "endqty": end, "next_usage": next, "remainder_last": remainder,
            })),
        );
        assert_eq!(values(&result)[..4], expected);
        assert_eq!(result["summary"]["total_legacy_qty"], 33.0);
        assert_eq!(result["summary"]["difference"], difference);
    }
}

#[test]
fn endqty_order_accepts_sheet_and_priority_only() {
    let inputs = input::read(&[input_file(&[
        counting,
        legacy,
        product,
        on_hand_ample,
        usages,
        receipts,
    ])])
    .unwrap();
    let only_endqty = |order: &str| {
        let steps = json!({
            "exact_batch": false, "endqty": true, "endqty_order": order,
            "next_usage": false, "remainder_last": false,
        });
        values(&run(&inputs, settings(steps)))[..4].to_vec()
    };
    // Qty LEGACY 16, ENDQTY 5 + 8 + 10 + 10. Next Usage: B-LAST 6, B-USE 5.
    assert_eq!(only_endqty("sheet"), [5.0, 8.0, 3.0, 0.0]);
    assert_eq!(only_endqty("priority"), [0.0, 0.0, 6.0, 10.0]);
    assert!(
        serde_json::from_value::<reconcile::Settings>(settings(json!({ "endqty_order": "acak" })))
            .is_err()
    );
}

#[test]
fn honors_period_and_edited_site_mapping_and_caps_endqty() {
    let inputs = input::read(&[input_file(&TABLES)]).unwrap();
    let mapped = |site: &str, warehouse: &str| {
        json!({
            "period": "202606", "warehouses": { " alt ": { "site": site, "warehouse": warehouse } },
            "steps": { "remainder_last": false },
        })
    };
    let result = run(&inputs, mapped("s-a", "W-1"));
    assert_eq!(values(&result), [2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(result["summary"]["total_legacy_qty"], 2.0);
    assert_eq!(result["summary"]["totals_equal"], true);
    let result = run(&inputs, mapped("S-B", "W-2"));
    assert_eq!(values(&result), [0.0; 7]);
    assert_eq!(result["summary"]["status_counts"]["qty_difference"], 1);
    assert_eq!(result["summary"]["groups"][3]["site"], "S-B");
    assert!(
        reconcile::run(
            &inputs,
            serde_json::from_value(json!({
                "period": "202606", "warehouses": {},
            }))
            .unwrap()
        )
        .is_err()
    );
}

#[test]
fn reads_app_monitoring_product_and_transaction_downloads() {
    let monitoring = input::read(&[input_file(&[
        counting,
        legacy,
        monitoring_product,
        on_hand,
        monitoring_transactions,
    ])])
    .unwrap();
    let preview = serde_json::to_value(monitoring.preview()).unwrap();
    let roles: Vec<_> = preview["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|table| table["role"].as_str().unwrap())
        .collect();
    assert_eq!(
        roles,
        ["counting", "legacy", "product", "on_hand", "next_usages"]
    );
    assert_eq!(preview["missing"], json!([]));

    let standard =
        input::read(&[input_file(&[counting, legacy, product, on_hand, usages])]).unwrap();
    let only_usage = json!({
        "exact_batch": false, "endqty": false, "next_usage": true, "remainder_last": false,
    });
    for steps in [json!({}), only_usage.clone()] {
        let ours = run(&monitoring, settings(steps.clone()));
        let theirs = run(&standard, settings(steps));
        assert_eq!(ours["status"], "complete");
        assert_eq!(values(&ours), values(&theirs));
        assert_eq!(ours["summary"], theirs["summary"]);
        assert_eq!(ours["errors"], theirs["errors"]);
    }
    // Receipt B-LAST 50 dan B-START 40 tidak ikut: Next Usage tetap B-USE 5 dan B-LAST 6.
    assert_eq!(
        values(&run(&monitoring, settings(only_usage)))[..4],
        [0.0, 0.0, 5.0, 6.0]
    );

    let receipts_only = input::read(&[
        input_file(&[
            counting,
            legacy,
            monitoring_product,
            on_hand,
            monitoring_receipts,
        ]),
        Arc::new(InputFile {
            name: "Onhand.xlsx".into(),
            bytes: workbook(&[monitoring_on_hand]),
        }),
    ])
    .unwrap();
    let preview = serde_json::to_value(receipts_only.preview()).unwrap();
    assert_eq!(preview["unrecognized_files"], json!(["Onhand.xlsx"]));
    assert_eq!(
        run(&receipts_only, settings(json!({}))),
        json!({
            "status": "row_errors", "errors": [{
                "file": "Sintetis.xlsx", "sheet": "Data", "row": 1,
                "message": "NEXT_USAGES tidak berisi baris Issue. Unduh lagi Inventory Transaction report dengan Direction Issue atau All.",
            }],
        })
    );
}

#[test]
fn last_prod_cannot_supply_usage_and_next_usages_is_optional() {
    let inputs =
        input::read(&[input_file(&[counting, legacy, product, on_hand, receipts])]).unwrap();
    let result = run(&inputs, settings(json!({ "remainder_last": false })));
    assert_eq!(values(&result)[..4], [5.0, 8.0, 0.0, 0.0]);
    assert_eq!(result["summary"]["status_counts"]["qty_difference"], 2);
}

#[test]
fn legacy_detects_lot_and_pack_without_explicit_batch_header() {
    fn lot_pack(book: &mut Workbook) {
        let sheet = book.add_worksheet();
        strings(
            sheet,
            0,
            &[
                "Period",
                "Part Number",
                "CustID",
                "Lot Number",
                "PackNo",
                "Qty",
                "Warehouse",
            ],
        );
        strings(
            sheet,
            1,
            &["202607", "PN-A", "Cust-A", "LOT-1", "7", "6", "W-1"],
        );
    }
    let inputs = input::read(&[input_file(&[counting, lot_pack, product, on_hand])]).unwrap();
    let result = run(&inputs, settings(json!({})));
    assert_eq!(values(&result), [0.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
}

#[test]
fn invalid_input_rows_are_reported_with_their_source() {
    fn malformed(book: &mut Workbook) {
        let sheet = book.add_worksheet().set_name("Sumber sintetis").unwrap();
        strings(
            sheet,
            0,
            &[
                "Period",
                "Part Number",
                "CustID",
                "BATCH_NUMBER",
                "Qty",
                "Warehouse",
            ],
        );
        strings(
            sheet,
            1,
            &["202607", "PN-A", "Cust-A", "B-START", "bukan angka", "W-1"],
        );
    }
    let inputs = input::read(&[input_file(&[counting, malformed, product, on_hand])]).unwrap();
    let result = run(&inputs, settings(json!({})));
    assert_eq!(
        result,
        json!({
            "status": "row_errors", "errors": [{
                "file": "Sintetis.xlsx", "sheet": "Sumber sintetis", "row": 2, "message": "Qty LEGACY harus berupa angka.",
            }],
        })
    );
}

async fn call(
    app: &Router,
    cookie: Option<&str>,
    method: &str,
    path: &str,
    json: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/api/apps/counting-app{path}"))
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(json.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    if status == StatusCode::OK {
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
    }
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        },
    )
}

#[tokio::test]
async fn admin_can_reuse_per_file_uploads_and_other_users_cannot_access_them() {
    let app = crate::router(crate::tests::app_state());
    let admin = crate::tests::admin_cookie(&app).await;
    let (_, user) = crate::tests::active_user(&app, &admin, "counting-uji@example.com").await;
    let (status, created) = call(&app, Some(&admin), "POST", "/sessions", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let session = format!("/sessions/{}", created["id"].as_str().unwrap());
    for (method, path) in [
        ("POST", "/sessions".to_string()),
        ("PUT", format!("{session}/files/0")),
        ("POST", format!("{session}/inspect")),
        ("POST", format!("{session}/process")),
        ("DELETE", session.clone()),
    ] {
        assert_eq!(
            call(&app, None, method, &path, Value::Null).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            call(&app, Some(&user), method, &path, Value::Null).await.0,
            StatusCode::FORBIDDEN
        );
    }
    for (slot, tables) in [&TABLES[..3], &TABLES[3..]].into_iter().enumerate() {
        let file = json!({ "name": format!("Sintetis-{slot}.xlsx"), "base64": STANDARD.encode(workbook(tables)) });
        let path = format!("{session}/files/{slot}");
        assert_eq!(
            call(&app, Some(&admin), "PUT", &path, file.clone()).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            call(&app, Some(&admin), "PUT", &path, file).await.0,
            StatusCode::NO_CONTENT
        );
    }
    let (status, preview) = call(
        &app,
        Some(&admin),
        "POST",
        &format!("{session}/inspect"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["tables"].as_array().unwrap().len(), 6);
    let (status, result) = call(
        &app,
        Some(&admin),
        "POST",
        &format!("{session}/process"),
        settings(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["summary"]["total_counted"], 30.0);
    let (status, variant) = call(
        &app,
        Some(&admin),
        "POST",
        &format!("{session}/process"),
        settings(json!({ "remainder_last": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(variant["summary"]["total_counted"], 20.0);
    assert_eq!(
        call(&app, Some(&admin), "DELETE", &session, Value::Null)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(
            &app,
            Some(&admin),
            "POST",
            &format!("{session}/inspect"),
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}

async fn set_departments(app: &Router, admin: &str, id: i64, departments: Value) {
    let request = Request::builder()
        .method("POST")
        .uri(format!("/api/admin/users/{id}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, admin)
        .body(Body::from(
            json!({ "departments": departments }).to_string(),
        ))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn ppic_department_opens_the_app_for_one_user_and_revoking_closes_it() {
    const EMAIL: &str = "staf-uji@example.com";
    let mut state = crate::tests::app_state();
    Arc::get_mut(&mut state)
        .unwrap()
        .auth
        .departments
        .push(DEPARTEMEN.into());
    let app = crate::router(state);
    let admin = crate::tests::admin_cookie(&app).await;
    let (id, user) = crate::tests::active_user(&app, &admin, EMAIL).await;
    let (_, other) = crate::tests::active_user(&app, &admin, "review-uji@example.com").await;
    assert_eq!(
        call(&app, Some(&user), "POST", "/sessions", Value::Null)
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    set_departments(&app, &admin, id, json!(["Review", "ppic"])).await;
    // Perubahan akses mengeluarkan user. Setelah masuk lagi, aplikasinya terbuka.
    assert_eq!(
        call(&app, Some(&user), "POST", "/sessions", Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let user = crate::tests::login_again(&app, EMAIL).await;
    let (status, created) = call(&app, Some(&user), "POST", "/sessions", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let session = format!("/sessions/{}", created["id"].as_str().unwrap());
    for (slot, tables) in [&TABLES[..3], &TABLES[3..]].into_iter().enumerate() {
        let file = json!({ "name": format!("Sintetis-{slot}.xlsx"), "base64": STANDARD.encode(workbook(tables)) });
        assert_eq!(
            call(
                &app,
                Some(&user),
                "PUT",
                &format!("{session}/files/{slot}"),
                file
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
    }
    let (status, result) = call(
        &app,
        Some(&user),
        "POST",
        &format!("{session}/process"),
        settings(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["summary"]["total_counted"], 30.0);
    // Sesi tetap milik pembuatnya: admin dan user lain tidak bisa membukanya.
    assert_eq!(
        call(
            &app,
            Some(&admin),
            "POST",
            &format!("{session}/inspect"),
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            Some(&other),
            "POST",
            &format!("{session}/inspect"),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    // Mencabut akses mengeluarkan user, dan sesi Counting lamanya tetap tertutup setelah masuk lagi.
    set_departments(&app, &admin, id, json!(["Review"])).await;
    assert_eq!(
        call(
            &app,
            Some(&user),
            "POST",
            &format!("{session}/inspect"),
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let user = crate::tests::login_again(&app, EMAIL).await;
    assert_eq!(
        call(
            &app,
            Some(&user),
            "POST",
            &format!("{session}/inspect"),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test(start_paused = true)]
async fn session_checks_owner_and_expires_without_another_request() {
    let store = Sessions::default();
    let user = Pengguna(crate::acl::AuthUser {
        id: 11,
        email: String::new(),
        name: String::new(),
        departments: Vec::new(),
        big_five: false,
        role: crate::acl::Role::Admin,
    });
    create(user, Extension(store.clone())).await.unwrap();
    let id = store.lock().unwrap().keys().next().unwrap().clone();
    assert!(session(&mut store.lock().unwrap(), &id, 12).is_err());
    tokio::time::advance(SESSION_TTL - Duration::from_secs(1)).await;
    assert!(session(&mut store.lock().unwrap(), &id, 11).is_ok());
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(session(&mut store.lock().unwrap(), &id, 11).is_err());
    tokio::task::yield_now().await;
    assert!(store.lock().unwrap().is_empty());
}

#[test]
fn size_limit_applies_to_each_file() {
    let file = |size| Upload {
        name: "Uji.xlsx".into(),
        base64: STANDARD.encode(vec![0; size]),
    };
    let a = decode(file(FILE_LIMIT)).unwrap();
    let b = decode(file(FILE_LIMIT)).unwrap();
    assert_eq!(a.bytes.len() + b.bytes.len(), 2 * FILE_LIMIT);
    assert_eq!(
        decode(file(FILE_LIMIT + 1))
            .err()
            .unwrap()
            .into_response()
            .status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
}

#[test]
fn unlabeled_total_rows_are_skipped_and_counting_pn_covers_items_missing_from_product() {
    fn counting_with_pn(book: &mut Workbook) {
        let sheet = book.add_worksheet().set_name("Hitung").unwrap();
        strings(
            sheet,
            0,
            &[
                "Journal",
                "Item number",
                "Site",
                "Warehouse",
                "Batch number",
                "Counted",
                "PN",
                "Customer name",
            ],
        );
        for (row, item, batch, pn, customer) in [
            (1, "I-01", "B-START", "PN-SALAH", "Cust-X"),
            (2, "I-BARU", "B-BARU", "PN-BARU", "Cust-A"),
        ] {
            strings(sheet, row, &["J-U", item, "S-A", "W-1", batch]);
            sheet.write_row(row, 6, [pn, customer]).unwrap();
        }
        sheet.write_number(3, 5, 99).unwrap();
    }
    fn legacy_with_total(book: &mut Workbook) {
        let sheet = book.add_worksheet().set_name("Stok").unwrap();
        strings(
            sheet,
            0,
            &[
                "Period",
                "Part Number",
                "CustID",
                "BATCH_NUMBER",
                "Qty",
                "Warehouse",
            ],
        );
        for (row, pn, batch, qty) in [(1, "PN-A", "B-START", 2), (2, "PN-BARU", "B-BARU", 5)] {
            strings(sheet, row, &["202607", pn, "Cust-A", batch]);
            sheet.write_number(row, 4, qty).unwrap();
            sheet.write_string(row, 5, "W-1").unwrap();
        }
        sheet.write_number(3, 4, 7).unwrap();
    }
    let inputs = input::read(&[input_file(&[
        counting_with_pn,
        legacy_with_total,
        product,
        on_hand,
    ])])
    .unwrap();
    let result = run(&inputs, settings(json!({})));
    assert_eq!(result["status"], "complete");
    assert_eq!(result["errors"], json!([]));
    assert_eq!(values(&result), [2.0, 5.0]);
    assert_eq!(
        result["summary"]["status_counts"],
        json!({"matched": 2, "qty_difference": 0, "app_only": 0, "legacy_only": 0})
    );
}
