//! `brother_ql/labels.py` (brother_ql 0dee94b): the labels and their sizes in dots.
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).

/// `class FormFactor(IntEnum)` (`labels.py:10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormFactor {
    DieCut = 1,
    Endless = 2,
    RoundDieCut = 3,
    PtouchEndless = 4,
}

/// `class Color(IntEnum)` (`labels.py:25`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    BlackWhite = 0,
    BlackRedWhite = 1,
}

/// `class Label` (`labels.py:36`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub identifier: &'static str,
    pub tape_size: (i64, i64),
    pub form_factor: FormFactor,
    pub dots_total: (usize, usize),
    pub dots_printable: (usize, usize),
    pub offset_r: usize,
    pub feed_margin: u16,
    pub restricted_to_models: &'static [&'static str],
    pub color: Color,
}

impl Label {
    /// `works_with_model` (`labels.py:63`).
    pub fn works_with_model(&self, model: &str) -> bool {
        !(!self.restricted_to_models.is_empty() && !self.restricted_to_models.contains(&model))
    }

    /// `name` (`labels.py:71`).
    pub fn name(&self) -> String {
        let mut out = if self.identifier.contains('x') {
            format!("{}mm x {}mm die-cut", self.tape_size.0, self.tape_size.1)
        } else if self.identifier.starts_with('d') {
            format!("{}mm round die-cut", self.tape_size.0)
        } else {
            format!("{}mm endless", self.tape_size.0)
        };
        if self.color == Color::BlackRedWhite {
            out += " (black/red/white)";
        }
        out
    }
}

const QL_10XX: &[&str] = &["QL-1050", "QL-1060N", "QL-1100", "QL-1110NWB", "QL-1115NWB"];

/// `Label(identifier, tape_size, form_factor, dots_total, dots_printable, offset_r)` with the
/// defaults of `labels.py:56-61`.
const fn label(
    identifier: &'static str,
    tape_size: (i64, i64),
    form_factor: FormFactor,
    dots_total: (usize, usize),
    dots_printable: (usize, usize),
    offset_r: usize,
) -> Label {
    Label {
        identifier,
        tape_size,
        form_factor,
        dots_total,
        dots_printable,
        offset_r,
        feed_margin: 0,
        restricted_to_models: &[],
        color: Color::BlackWhite,
    }
}

/// `ALL_LABELS` (`labels.py:83-111`), in its order.
pub fn all_labels() -> Vec<Label> {
    use FormFactor::*;
    let l = label;
    vec![
        Label {
            feed_margin: 35,
            ..l("12", (12, 0), Endless, (142, 0), (106, 0), 29)
        },
        Label {
            feed_margin: 35,
            ..l("29", (29, 0), Endless, (342, 0), (306, 0), 6)
        },
        Label {
            feed_margin: 35,
            ..l("38", (38, 0), Endless, (449, 0), (413, 0), 12)
        },
        Label {
            feed_margin: 35,
            ..l("50", (50, 0), Endless, (590, 0), (554, 0), 12)
        },
        Label {
            feed_margin: 35,
            ..l("54", (54, 0), Endless, (636, 0), (590, 0), 0)
        },
        Label {
            feed_margin: 35,
            ..l("62", (62, 0), Endless, (732, 0), (696, 0), 12)
        },
        Label {
            feed_margin: 35,
            color: Color::BlackRedWhite,
            ..l("62red", (62, 0), Endless, (732, 0), (696, 0), 12)
        },
        Label {
            feed_margin: 35,
            restricted_to_models: QL_10XX,
            ..l("102", (102, 0), Endless, (1200, 0), (1164, 0), 12)
        },
        Label {
            feed_margin: 35,
            restricted_to_models: QL_10XX,
            ..l("103", (104, 0), Endless, (1224, 0), (1200, 0), 12)
        },
        l("17x54", (17, 54), DieCut, (201, 636), (165, 566), 0),
        l("17x87", (17, 87), DieCut, (201, 1026), (165, 956), 0),
        l("23x23", (23, 23), DieCut, (272, 272), (202, 202), 42),
        l("29x42", (29, 42), DieCut, (342, 495), (306, 425), 6),
        l("29x90", (29, 90), DieCut, (342, 1061), (306, 991), 6),
        l("39x90", (38, 90), DieCut, (449, 1061), (413, 991), 12),
        l("39x48", (39, 48), DieCut, (461, 565), (425, 495), 6),
        l("52x29", (52, 29), DieCut, (614, 341), (578, 271), 0),
        l("60x86", (60, 87), DieCut, (708, 1024), (672, 954), 18),
        l("62x29", (62, 29), DieCut, (732, 341), (696, 271), 12),
        l("62x100", (62, 100), DieCut, (732, 1179), (696, 1109), 12),
        Label {
            restricted_to_models: QL_10XX,
            ..l("102x51", (102, 51), DieCut, (1200, 596), (1164, 526), 12)
        },
        Label {
            restricted_to_models: QL_10XX,
            ..l(
                "102x152",
                (102, 153),
                DieCut,
                (1200, 1804),
                (1164, 1660),
                12,
            )
        },
        Label {
            restricted_to_models: &["QL-1100", "QL-1110NWB"],
            ..l(
                "103x164",
                (104, 164),
                DieCut,
                (1224, 1941),
                (1200, 1822),
                12,
            )
        },
        Label {
            feed_margin: 35,
            ..l("d12", (12, 12), RoundDieCut, (142, 142), (94, 94), 113)
        },
        l("d24", (24, 24), RoundDieCut, (284, 284), (236, 236), 42),
        l("d58", (58, 58), RoundDieCut, (688, 688), (618, 618), 51),
        Label {
            feed_margin: 14,
            ..l("pt24", (24, 0), PtouchEndless, (128, 0), (128, 0), 0)
        },
    ]
}

/// `LabelsManager().get_label_by_identifier(identifier)` (`labels.py:117`, through
/// `ElementsManager.get_element_by_identifier`, `helpers.py:43-51`).
pub fn get_label_by_identifier(identifier: &str) -> Result<Label, String> {
    all_labels()
        .into_iter()
        .find(|l| l.identifier == identifier)
        .ok_or_else(|| format!("Unknown label: {identifier}"))
}
