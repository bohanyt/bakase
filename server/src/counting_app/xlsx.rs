use super::reconcile::{Status, Summary, UploadRow};
use base64::{Engine, engine::general_purpose::STANDARD};
use rust_xlsxwriter::{Format, Workbook, XlsxError};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Download {
    name: &'static str,
    base64: String,
}

const EXPORT_ERROR: &str =
    "File hasil belum bisa dibuat. Periksa panjang teks dan jumlah baris pada input.";

pub(super) fn upload(lines: &[UploadRow], appended: &[UploadRow]) -> Result<Download, String> {
    build("Counting Upload.xlsx", |book| {
        let sheet = book.add_worksheet().set_name("Sheet1")?;
        let headers = [
            "Journal",
            "Item number",
            "Site",
            "Warehouse",
            "Batch number",
            "Counted",
        ];
        sheet.write_row(0, 0, headers)?;
        let highlight = Format::new().set_background_color(0xFFEB9C);
        for (index, row) in lines.iter().chain(appended).enumerate() {
            let excel_row = index as u32 + 1;
            let values = [
                row.journal.as_str(),
                &row.item,
                &row.site,
                &row.warehouse,
                &row.batch,
            ];
            if index < lines.len() {
                sheet.write_row(excel_row, 0, values)?;
                sheet.write_number(excel_row, 5, row.counted)?;
            } else {
                sheet.write_row_with_format(excel_row, 0, values, &highlight)?;
                sheet.write_number_with_format(excel_row, 5, row.counted, &highlight)?;
            }
        }
        sheet.set_column_width(0, 16)?;
        sheet.set_column_width(1, 18)?;
        sheet.set_column_width(4, 22)?;
        Ok(())
    })
}

pub(super) fn recon(summary: &Summary) -> Result<Download, String> {
    build("Rekonsiliasi Counting app.xlsx", |book| {
        let sheet = book.add_worksheet().set_name("Recon")?;
        let heading = Format::new().set_bold().set_background_color(0xE3EDF5);
        for (index, (label, total)) in [
            ("Total app Counted", summary.total_counted),
            ("Total LEGACY Qty", summary.total_legacy_qty),
            ("Difference (LEGACY − app)", summary.difference),
            ("Grup dengan sisa", summary.remainder_groups as f64),
        ]
        .into_iter()
        .enumerate()
        {
            sheet.write_string_with_format(index as u32, 0, label, &heading)?;
            sheet.write_number(index as u32, 1, total)?;
        }
        for (index, (status, count)) in [
            (Status::Match, summary.status_counts.matched),
            (Status::QtyDifference, summary.status_counts.qty_difference),
            (Status::AppOnly, summary.status_counts.app_only),
            (Status::LegacyOnly, summary.status_counts.legacy_only),
        ]
        .into_iter()
        .enumerate()
        {
            sheet.write_string_with_format(index as u32, 3, status.label(), &heading)?;
            sheet.write_number(index as u32, 4, count as f64)?;
        }

        let headers = [
            "Site",
            "PN",
            "Customer",
            "LEGACY qty",
            "app Counted",
            "Difference",
            "Status",
            "Sisa ke baris terakhir",
        ];
        let last_column = headers.len() as u16 - 1;
        sheet.write_row_with_format(5, 0, headers, &heading)?;
        for (index, group) in summary.groups.iter().enumerate() {
            let row = index as u32 + 6;
            sheet.write_row(
                row,
                0,
                [&group.name.site, &group.name.pn, &group.name.customer].map(String::as_str),
            )?;
            sheet.write_row(row, 3, [group.legacy_qty, group.counted, group.difference])?;
            sheet.write_string(row, 6, group.status.label())?;
            sheet.write_number(row, 7, group.remainder)?;
        }
        sheet.set_column_width(0, 26)?;
        sheet.set_column_width(1, 22)?;
        sheet.set_column_width(2, 22)?;
        sheet.set_column_width(3, 19)?;
        sheet.set_column_width(4, 17)?;
        sheet.set_column_width(6, 18)?;
        sheet.set_column_width(7, 26)?;
        sheet.set_freeze_panes(6, 0)?;
        sheet.autofilter(5, 0, 5 + summary.groups.len() as u32, last_column)?;
        Ok(())
    })
}

fn build(
    name: &'static str,
    fill: impl FnOnce(&mut Workbook) -> Result<(), XlsxError>,
) -> Result<Download, String> {
    let mut book = Workbook::new();
    fill(&mut book).map_err(|_| EXPORT_ERROR)?;
    let bytes = book.save_to_buffer().map_err(|_| EXPORT_ERROR)?;
    Ok(Download {
        name,
        base64: STANDARD.encode(bytes),
    })
}
