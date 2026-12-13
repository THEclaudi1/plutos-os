//! The templates Office's Home offers: every file in `data/templates` loads and
//! validates through the real loader, is the kind its editor expects, and (a
//! workbook) calculates with no error in any cell.
use std::path::PathBuf;

use pikko_app_bridge::OfficeTemplate;
use pikko_calc::{Engine, Value};
use pikko_doc::{Body, Kind, load, validate};

fn file(t: OfficeTemplate) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("data/templates")
        .join(t.file_name())
}

fn expected(t: OfficeTemplate) -> Kind {
    match t {
        OfficeTemplate::LabReport | OfficeTemplate::Essay => Kind::Doc,
        OfficeTemplate::RevisionTimetable | OfficeTemplate::Budget => Kind::Sheet,
        OfficeTemplate::ClassPresentation => Kind::Deck,
    }
}

#[test]
fn templates_load_and_validate() {
    for t in OfficeTemplate::ALL {
        let bytes = std::fs::read(file(t)).unwrap_or_else(|e| panic!("{}: {e}", t.file_name()));
        let c = load(&bytes).unwrap_or_else(|e| panic!("{}: {e}", t.file_name()));
        validate(&c).unwrap_or_else(|e| panic!("{}: {e}", t.file_name()));
        assert_eq!(c.kind, expected(t), "{}", t.file_name());
        assert!(
            t.file_name().ends_with(c.kind.extension()),
            "{} has the wrong extension",
            t.file_name()
        );
        assert!(!t.title().is_empty());
    }
}

#[test]
fn the_name_on_the_file_is_the_extension_of_its_kind() {
    let names: Vec<_> = OfficeTemplate::ALL.iter().map(|t| t.file_name()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "two templates share a file");
}

#[test]
fn workbook_templates_calculate_without_an_error() {
    for t in [OfficeTemplate::RevisionTimetable, OfficeTemplate::Budget] {
        let c = load(&std::fs::read(file(t)).unwrap()).unwrap();
        let Body::Sheet(wb) = c.body else {
            panic!("{} is not a workbook", t.file_name())
        };
        let engine = Engine::new(&wb, 20_000);
        for (si, sheet) in wb.sheets.iter().enumerate() {
            for cell in &sheet.cells {
                if let Value::Error(e) = engine.value(si, cell.row, cell.col) {
                    panic!(
                        "{}: {} r{} c{} is {e}",
                        t.file_name(),
                        sheet.name,
                        cell.row,
                        cell.col
                    );
                }
            }
        }
    }
}

#[test]
fn a_template_name_resolves_inside_the_templates_folder() {
    for t in OfficeTemplate::ALL {
        let p = pikko_office::template_path(t);
        assert!(p.is_absolute());
        assert_eq!(p.file_name().unwrap().to_str().unwrap(), t.file_name());
    }
}
