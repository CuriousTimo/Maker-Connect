//! PrusaLink's `tests/test_prusa_link.py` (`171148ce`): Tests of the SD card handling of the
//! PrusaLink class. The source calls the methods on a `MagicMock` and checks the calls; here the
//! methods' bodies ([`sd_attach_to`], [`sd_tree_updated_on`]) run on the port's own SDK printer
//! and the test checks what they did.

use maker_connect_sdk::consts::PrinterType;
use serde_json::Map;

use super::*;
use crate::ports::prusalink::helpers::SerialQueue as HelperQueue;
use crate::ports::prusalink::instruction::Instruction;
use crate::ports::prusalink::keepalive::Keepalive;
use crate::ports::prusalink::sd_card::{PurePath, add_file};

struct NoQueue;

impl HelperQueue for NoQueue {
    fn enqueue_one(&self, _: Arc<Instruction>, _: bool) {}
    fn enqueue_list(&self, _: Vec<Arc<Instruction>>, _: bool) {}
}

fn my_printer() -> Arc<MyPrinter> {
    let sdk = Printer::new(Some(PrinterType::I3Mk3S), Some("SN"), Some("FP"), true).unwrap();
    MyPrinter::new(
        sdk,
        Keepalive::new(Arc::new(NoQueue)),
        Arc::new(Mutex::new(Model::new())),
        false,
    )
    .unwrap()
}

fn tree(name: &str) -> File {
    let root = File::new(SD_STORAGE_NAME, true, None, Map::new());
    add_file(
        &root,
        &PurePath::new("/"),
        name,
        "A~1.GCO",
        vec![("size", json!(1))],
    )
    .unwrap();
    root
}

/// The SD card is attached as a storage without the path on the disk (`:10-17`)
#[test]
fn test_sd_attach() {
    let printer = my_printer();
    sd_attach_to(&printer.printer, &tree("a.gcode")).unwrap();
    let storage = printer.printer.fs.storage_dict()[SD_STORAGE_NAME].clone();
    assert_eq!(storage.storage, SD_STORAGE_NAME);
    assert_eq!(storage.path_storage.as_deref(), Some(""));
    assert!(!storage.use_inotify);
    assert_eq!(storage.storage_type, StorageType::SdCard);
    let info = printer.printer.fs.file_info("/SD Card").unwrap();
    assert_eq!(info["children"][0]["name"], "a.gcode");
}

/// The new listing of the SD card is given to the SDK (`:20-26`)
#[test]
fn test_sd_tree_updated() {
    let printer = my_printer();
    sd_attach_to(&printer.printer, &tree("a.gcode")).unwrap();
    let new_tree = tree("new.gcode");
    sd_tree_updated_on(&printer, &new_tree).unwrap();
    let info = printer.printer.fs.file_info("/SD Card").unwrap();
    assert_eq!(info["children"][0]["name"], "new.gcode");
}
