//! `brother_ql/models.py` (brother_ql 0dee94b): the models and what each supports.
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).

/// `class Model` (`models.py:9`), with the `attrib` defaults of `models.py:15-39`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub identifier: &'static str,
    pub min_max_length_dots: (u32, u32),
    pub min_max_feed: (u32, u32),
    pub number_bytes_per_row: usize,
    pub additional_offset_r: u32,
    pub mode_setting: bool,
    pub cutting: bool,
    pub expanded_mode: bool,
    pub compression: bool,
    pub two_color: bool,
    pub num_invalidate_bytes: usize,
}

/// `Model(identifier, min_max_length_dots)` with every other attribute at its default.
const fn model(identifier: &'static str, min_max_length_dots: (u32, u32)) -> Model {
    Model {
        identifier,
        min_max_length_dots,
        min_max_feed: (35, 1500),
        number_bytes_per_row: 90,
        additional_offset_r: 0,
        mode_setting: true,
        cutting: true,
        expanded_mode: true,
        compression: true,
        two_color: false,
        num_invalidate_bytes: 200,
    }
}

impl Model {
    /// `Model.name` (`models.py:42`).
    pub fn name(&self) -> &'static str {
        self.identifier
    }
}

/// `ALL_MODELS` (`models.py:45-65`), in its order.
pub fn all_models() -> Vec<Model> {
    let m = model;
    vec![
        Model {
            compression: false,
            mode_setting: false,
            expanded_mode: false,
            cutting: false,
            ..m("QL-500", (295, 11811))
        },
        Model {
            compression: false,
            mode_setting: false,
            ..m("QL-550", (295, 11811))
        },
        Model {
            compression: false,
            mode_setting: false,
            ..m("QL-560", (295, 11811))
        },
        Model {
            compression: false,
            mode_setting: false,
            ..m("QL-570", (150, 11811))
        },
        m("QL-580N", (150, 11811)),
        m("QL-650TD", (295, 11811)),
        Model {
            compression: false,
            mode_setting: false,
            ..m("QL-700", (150, 11811))
        },
        m("QL-710W", (150, 11811)),
        m("QL-720NW", (150, 11811)),
        Model {
            two_color: true,
            compression: false,
            num_invalidate_bytes: 400,
            ..m("QL-800", (150, 11811))
        },
        Model {
            two_color: true,
            num_invalidate_bytes: 400,
            ..m("QL-810W", (150, 11811))
        },
        Model {
            two_color: true,
            num_invalidate_bytes: 400,
            ..m("QL-820NWB", (150, 11811))
        },
        Model {
            number_bytes_per_row: 162,
            additional_offset_r: 44,
            ..m("QL-1050", (295, 35433))
        },
        Model {
            number_bytes_per_row: 162,
            additional_offset_r: 44,
            ..m("QL-1060N", (295, 35433))
        },
        Model {
            number_bytes_per_row: 162,
            additional_offset_r: 44,
            ..m("QL-1100", (301, 35434))
        },
        Model {
            number_bytes_per_row: 162,
            additional_offset_r: 44,
            ..m("QL-1110NWB", (301, 35434))
        },
        Model {
            number_bytes_per_row: 162,
            additional_offset_r: 44,
            ..m("QL-1115NWB", (301, 35434))
        },
        Model {
            number_bytes_per_row: 16,
            ..m("PT-P750W", (31, 14172))
        },
        Model {
            number_bytes_per_row: 70,
            ..m("PT-P900W", (57, 28346))
        },
    ]
}

/// `ModelsManager().get_model_by_identifier(identifier)` (`models.py:71`, through
/// `ElementsManager.get_element_by_identifier`, `helpers.py:43-51`).
pub fn get_model_by_identifier(identifier: &str) -> Result<Model, String> {
    all_models()
        .into_iter()
        .find(|m| m.identifier == identifier)
        .ok_or_else(|| format!("Unknown model: {identifier}"))
}
