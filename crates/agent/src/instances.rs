//! #219: the devices added to this agent, each an instance with its own folder, settings file,
//! registration and card. The list is kept in one file, as PrusaLink keeps its printers in
//! `multi_instance.ini` (`prusa/link/multi_instance/const.py:25`); a new one gets the next number
//! after the highest of those listed (`config_component.py:212-217` `_get_highest_printer_number`);
//! removing one deletes its folder (`remove_printers`, `:392-400`).
//! Ours (UI side, nothing on the wire): the file `devices.ini` with the agent's hub address and a
//! folder per line, the folder `<kind's folder>-<n>`, a kind's own folder from before #219 counted
//! as its number 1, and a folder still on disk never used for a new one.

use super::{Kind, Settings};
use std::path::Path;

const FILE: &str = "devices.ini";

/// The agent's hub, the same for all its devices (the page's Hub form).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Hub {
    pub hostname: String,
    pub port: u16,
    pub tls: bool,
}

/// `devices.ini`: the hub and the added devices' folders in the order they were added.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct List {
    pub hub: Hub,
    pub folders: Vec<String>,
}

impl List {
    /// `None` while the agent has no list (an agent from before #219, or a new one).
    fn read(dir: &Path) -> Option<List> {
        let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
        let mut list = List::default();
        let mut section = "";
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if line.starts_with('[') {
                section = line.trim_matches(['[', ']']);
                continue;
            }
            match (section, line.split_once('=')) {
                ("hub", Some((k, v))) => match k.trim() {
                    "hostname" => list.hub.hostname = v.trim().to_owned(),
                    "port" => list.hub.port = v.trim().parse().unwrap_or(0),
                    "tls" => list.hub.tls = v.trim() == "True",
                    _ => {}
                },
                ("devices", _) => list.folders.push(line.to_owned()),
                _ => {}
            }
        }
        Some(list)
    }

    pub(crate) fn save(&self, dir: &Path) {
        let mut text = format!(
            "[hub]\nhostname = {}\nport = {}\ntls = {}\n\n[devices]\n",
            self.hub.hostname,
            self.hub.port,
            if self.hub.tls { "True" } else { "False" }
        );
        for f in &self.folders {
            text += f;
            text += "\n";
        }
        let path = dir.join(FILE);
        if let Err(e) = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&path, text)) {
            log::warn!("{}: {e}", path.display());
        }
    }

    /// The agent's list; the first time, made from the folders before #219: every kind had its
    /// own folder, made on each start whether used or not; those used (turned on, or registered
    /// at the hub) are the agent's devices, each as it is, with the hub one of them has.
    pub(crate) fn load(dir: &Path) -> List {
        if let Some(list) = List::read(dir) {
            return list;
        }
        let mut list = List::default();
        let folders = Kind::ALL
            .iter()
            .map(|k| k.folder())
            .chain(LEGACY_LABELWRITERS.iter().map(|(f, _)| *f));
        for folder in folders {
            let s = Settings::read(&Settings::path(&dir.join(folder)));
            if list.hub.hostname.is_empty() && !s.hostname.is_empty() {
                list.hub = Hub {
                    hostname: s.hostname.clone(),
                    port: s.port,
                    tls: s.tls,
                };
            }
            if s.on || !s.token.is_empty() {
                list.folders.push(folder.to_owned());
            }
        }
        list.save(dir);
        list
    }
}

/// A listed folder's kind: its file's `[printer] type`, else (a file from before #219 that has
/// none yet) the kind whose own folder it is.
pub(crate) fn kind_of(dir: &Path, folder: &str) -> Option<Kind> {
    let s = Settings::read(&Settings::path(&dir.join(folder)));
    Kind::from_type(s.printer_type)
        .or_else(|| Kind::from_type(legacy_type(folder)?))
        .or_else(|| Kind::ALL.into_iter().find(|k| k.folder() == folder))
}

/// #220: the LabelWriter folders from before #220, one kind per model, with their type. Their
/// devices keep working: their file has no device URI, so they take the first printer of their model.
pub(crate) const LEGACY_LABELWRITERS: [(&str, &str); 4] = [
    ("labelwriter-450", "dymo.labelwriter-450"),
    ("labelwriter-320", "dymo.labelwriter-320"),
    ("labelwriter-330", "dymo.labelwriter-330"),
    ("labelwriter-400", "dymo.labelwriter-400"),
];

/// The type of a LabelWriter folder from before #220 (`labelwriter-<model>`, `-<n>` from #219 on).
pub(crate) fn legacy_type(folder: &str) -> Option<&'static str> {
    LEGACY_LABELWRITERS.iter().find_map(|(f, t)| {
        let rest = folder.strip_prefix(f)?;
        (rest.is_empty() || rest.strip_prefix('-')?.parse::<u32>().is_ok()).then_some(*t)
    })
}

/// A new device's folder: the next number after the highest of its kind listed, past any folder
/// of that name still on disk.
pub(crate) fn next_folder(dir: &Path, kind: Kind, listed: &[(&str, Kind)]) -> String {
    let mut n = listed
        .iter()
        .filter(|(_, k)| *k == kind)
        .filter_map(|(f, _)| kind.number(f))
        .max()
        .unwrap_or(0)
        + 1;
    while dir.join(format!("{}-{n}", kind.folder())).exists() {
        n += 1;
    }
    format!("{}-{n}", kind.folder())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mc-instances-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// An agent from before #219: the folders it used load as they are, each as its kind's
    /// instance 1, with their registrations; unused ones are not devices.
    #[test]
    fn old_single_folders_load_as_instance_one() {
        let root = dir("old");
        let mut marlin = Settings::load(&root.join("marlin"), Kind::Marlin.printer_type());
        marlin.token = "tok".into();
        marlin.hostname = "hub".into();
        marlin.port = 8460;
        marlin.save(&root.join("marlin"));
        let _ = Settings::load(&root.join("laser"), Kind::Laser.printer_type());
        let list = List::load(&root);
        assert_eq!(list.folders, ["marlin"]);
        assert_eq!(list.hub.hostname, "hub");
        assert_eq!(kind_of(&root, "marlin"), Some(Kind::Marlin));
        assert_eq!(Kind::Marlin.number("marlin"), Some(1));
        assert_eq!(List::load(&root), list, "kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Numbers only go up past the highest listed, and never onto a folder on disk.
    #[test]
    fn a_new_folder_is_numbered() {
        let root = dir("next");
        let q = Kind::Ql580n;
        assert_eq!(next_folder(&root, q, &[]), "brother-ql-580n-1");
        let listed = [
            ("brother-ql-580n", q),
            ("brother-ql-580n-4", q),
            ("laser-9", Kind::Laser),
        ];
        assert_eq!(next_folder(&root, q, &listed), "brother-ql-580n-5");
        std::fs::create_dir_all(root.join("brother-ql-580n-5")).unwrap();
        assert_eq!(next_folder(&root, q, &listed), "brother-ql-580n-6");
        assert_eq!(Kind::LabelWriter.number("dymo-labelwriter-2"), Some(2));
        assert_eq!(Kind::LabelWriter.number("dymo-labelwriter2"), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #220: a LabelWriter folder from before #220 loads as a LabelWriter of its model, with no URI.
    #[test]
    fn old_labelwriter_folders_keep_their_model() {
        let root = dir("lw");
        let mut s = Settings::load(&root.join("labelwriter-320"), "");
        s.token = "tok".into();
        s.printer_type = "";
        s.save(&root.join("labelwriter-320"));
        assert_eq!(List::load(&root).folders, ["labelwriter-320"]);
        assert_eq!(kind_of(&root, "labelwriter-320"), Some(Kind::LabelWriter));
        assert_eq!(
            legacy_type("labelwriter-450-2"),
            Some("dymo.labelwriter-450")
        );
        assert_eq!(legacy_type("labelwriter-4502"), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
