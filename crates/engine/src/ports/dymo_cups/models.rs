//! #220: the LabelWriter models the agent drives, each by its PPD. A printer's make and model is
//! `backendGetMakeModel` of its device ID (`ieee1284.c:339-445`, [`backend_get_make_model`]); **ours**
//! (owner 2026-12-06, #220): its PPD is the one whose `*ModelName` is that string. CUPS normalizes it
//! (`_ppdNormalizeMakeAndModel`) and picks the PPD in the scheduler's driver matching, neither in
//! `reference/cups-2.4.20`: **not checked**. A model with no PPD here is not supported. Its type on the
//! wire is `dymo.labelwriter-<slug>`, the slug of its hub profile (`profiles/dymo/labelwriter-<slug>.toml`).

use super::cups::ppd::PpdFile;
#[cfg(feature = "devices")]
use super::cups::usb_backend::backend_get_make_model;
use super::cups::{
    ppd_lw4xl, ppd_lw300, ppd_lw310, ppd_lw315, ppd_lw320, ppd_lw330, ppd_lw330t, ppd_lw400,
    ppd_lw400t, ppd_lw450, ppd_lw450dl, ppd_lw450t, ppd_lwduol,
};

/// A model: its PPD (`ppdOpenFile`) with its `*ModelName` and reasons (`*cupsIPPReason`), its wire type.
pub struct Model {
    /// The PPD's `*ModelName`.
    pub model_name: &'static str,
    /// `dymo.labelwriter-<slug>`.
    pub printer_type: &'static str,
    pub ppd: fn() -> PpdFile,
    pub reasons: &'static [(&'static str, &'static str, u32)],
}

macro_rules! model {
    ($m:ident, $open:ident, $slug:literal) => {
        Model {
            model_name: $m::MODEL_NAME,
            printer_type: concat!("dymo.labelwriter-", $slug),
            ppd: PpdFile::$open,
            reasons: $m::REASONS,
        }
    };
}

/// Every model with a PPD and a hub profile. Not here: the Twin Turbos (`lwtt.ppd`, `lw450tt.ppd`) and the
/// SE450 (`se450.ppd`), which have a PPD but no hub profile yet.
pub static MODELS: [Model; 13] = [
    model!(ppd_lw300, lw300, "300"),
    model!(ppd_lw310, lw310, "310"),
    model!(ppd_lw315, lw315, "315"),
    model!(ppd_lw320, lw320, "320"),
    model!(ppd_lw330, lw330, "330"),
    model!(ppd_lw330t, lw330t, "330-turbo"),
    model!(ppd_lw400, lw400, "400"),
    model!(ppd_lw400t, lw400t, "400-turbo"),
    model!(ppd_lw450, lw450, "450"),
    model!(ppd_lw450t, lw450t, "450-turbo"),
    model!(ppd_lw450dl, lw450dl, "450-duo-label"),
    model!(ppd_lw4xl, lw4xl, "4xl"),
    model!(ppd_lwduol, lwduol, "duo-label"),
];

impl Model {
    /// The model of a printer by its IEEE-1284 device ID: the PPD whose `*ModelName` is its
    /// [`backend_get_make_model`]; `None`: not supported.
    #[cfg(feature = "devices")]
    pub fn by_device_id(device_id: &str) -> Option<&'static Model> {
        let make_model = backend_get_make_model(device_id)?;
        MODELS.iter().find(|m| m.model_name == make_model)
    }

    /// The model of a wire type.
    pub fn by_type(printer_type: &str) -> Option<&'static Model> {
        MODELS.iter().find(|m| m.printer_type == printer_type)
    }

    /// The `MDL` its device URI has: the `*ModelName` without `DYMO `.
    pub fn mdl(&self) -> &'static str {
        self.model_name.trim_start_matches("DYMO ")
    }
}

#[cfg(all(test, feature = "devices"))]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_found_by_its_mdl_and_its_type() {
        let id = |mdl: &str| format!("MFG:DYMO;CMD: ;MDL:{mdl};CLASS:PRINTER;");
        let m = Model::by_device_id(&id("LabelWriter 450 Turbo")).unwrap();
        assert_eq!(m.printer_type, "dymo.labelwriter-450-turbo");
        assert_eq!((m.ppd)().modelname, "DYMO LabelWriter 450 Turbo");
        assert!(Model::by_device_id(&id("LabelWriter 450 Twin Turbo")).is_none());
        assert!(Model::by_device_id(&id("LabelWriter 550")).is_none());
        // the make already in the model: not added again
        assert_eq!(
            Model::by_device_id("MFG:DYMO;MDL:DYMO LabelWriter 400;")
                .unwrap()
                .printer_type,
            "dymo.labelwriter-400"
        );
        for m in &MODELS {
            assert_eq!(
                Model::by_type(m.printer_type).unwrap().model_name,
                m.model_name
            );
            assert_eq!(
                Model::by_device_id(&id(m.mdl())).unwrap().printer_type,
                m.printer_type
            );
        }
    }
}
