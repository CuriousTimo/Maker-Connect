//! The ports' geometry for the hub (HS1, `docs/archive/briefs/hs1-lw450-geometry.md`; B8 in
//! `docs/archive/plans/agent-engine.md`: "the hub takes each printer's geometry from its port's ported constants").
//! Built without the `devices` feature, so the hub can depend on it without the device crates.
//! Ours, thin: every value comes from the ported code beside it, nothing is computed here on its own.

/// One `PageSize` choice of a LabelWriter's PPD.
#[derive(Debug, Clone, PartialEq)]
pub struct PageGeometry {
    /// The choice's name (`w72h72`): unique in the PPD.
    pub name: &'static str,
    /// Its translation string as the PPD has it (`11353 Multi-Purpose`).
    pub text: Option<&'static str>,
    /// `*PaperDimension` (points): width, length.
    pub paper_dimension: [f32; 2],
    /// `*ImageableArea` (points): left, bottom, right, top.
    pub imageable_area: [f32; 4],
    /// `cupsMediaType` in the choice's code (1 = a continuous roll).
    pub cups_media_type: u32,
    /// The raster in dots, as `cups_raster_interpret_ppd` makes it for this choice (the page the
    /// port's PNG must be): `cupsWidth`, `cupsHeight`.
    pub dots: [u32; 2],
    /// The length a job gives for this choice (W2, [`lw450::length_mm`]).
    pub length_mm: u32,
    /// The `PaperDimension` width in mm, rounded as W2 rounds the length: for the hub's UI only
    /// (a job never sends it).
    pub width_mm: u32,
}

/// A roll with its labels in the page's raster, from DYMO Connect's catalogue (HS2b) on a PPD's pages.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogRoll {
    pub roll: crate::ports::dymo_connect_lw450::Roll,
    /// Its PPD page, as `page_sizes` gives it.
    pub page: PageGeometry,
    /// Its labels as x, y, width, height in the raster's dots. The 450's: DYMO's twips (1/1440 in) in
    /// points (/20), less the `ImageableArea`'s left and top edge, at 300 dpi. The twips' origin is taken as
    /// the page's left edge and its top (the raster's first row): NOT YET VERIFIED on the printer.
    pub cells: Vec<[f32; 4]>,
}

/// Every `PageSize` choice of a PPD, in PPD order, marked as the port marks it for a job of that size
/// (`page.rs` `make_page`: the PPD's defaults, no options, then `PageSize`).
fn page_sizes_of(
    open: fn() -> PpdFile,
    options: &'static [OptionData],
    sizes: &'static [SizeData],
) -> Vec<PageGeometry> {
    let names = {
        let mut ppd = open();
        ppd.mark_defaults();
        ppd.page_size_names()
    };
    let choices = options
        .iter()
        .find(|o| o.keyword == "PageSize")
        .map(|o| o.choices)
        .unwrap_or(&[]);
    let opened = || Some(open());
    names
        .into_iter()
        .filter_map(|name| {
            let mut ppd = lw450::marked_ppd(&opened, &[]).ok()?;
            ppd.mark_option("PageSize", name);
            let size = ppd.page_size(None)?;
            let header = cups_raster_interpret_ppd(&mut ppd, &[]).ok()?;
            let data = sizes.iter().find(|s| s.name == name)?;
            Some(PageGeometry {
                name,
                text: choices.iter().find(|c| c.name == name).and_then(|c| c.text),
                paper_dimension: data.paper_dimension,
                imageable_area: data.imageable_area,
                cups_media_type: data.cups_media_type,
                dots: [header.cups_width, header.cups_height],
                length_mm: lw450::length_mm(size.length),
                width_mm: lw450::length_mm(size.width),
            })
        })
        .collect()
}

use crate::ports::dymo_cups::cups::ppd::{OptionData, PpdFile, SizeData};
use crate::ports::dymo_cups::cups::raster::cups_raster_interpret_ppd;

/// The DYMO LabelWriter 320 (#25): its `PageSize` choices as the port's PPD code gives them (`lw320.ppd`), and
/// DYMO Connect's catalogue on them, as the 450's (owner, 2026-11-25: "dezelfde catalogus van DYMO Connect
/// gebruiken"). DYMO Connect does not list the 320, so no `ExcludedPapers` apply; every roll of the catalogue
/// is on a page of `lw320.ppd` with the same text (the test below).
pub mod lw320 {
    use super::{CatalogRoll, PageGeometry};
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::cups::ppd_lw320::{OPTIONS, SIZES};

    /// Every `PageSize` choice of `lw320.ppd`, in PPD order.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(PpdFile::lw320, OPTIONS, SIZES)
    }

    /// Every roll of the catalogue on the 320's pages, in its order.
    pub fn rolls() -> Vec<CatalogRoll> {
        super::catalogue_rolls(&page_sizes())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_catalogue_roll_is_on_a_page_of_the_320() {
            assert_eq!(page_sizes().len(), SIZES.len());
            let all = crate::ports::dymo_connect_lw450::ROLLS;
            let rolls = rolls();
            assert_eq!(rolls.len(), all.len());
            for r in &rolls {
                assert_eq!(r.page.text, Some(r.roll.paper), "{}", r.roll.sku);
            }
            // 11353 (S0722530): two labels, as on the 450
            let r = rolls.iter().find(|r| r.roll.sku == "S0722530").unwrap();
            assert_eq!(r.page.name, "w72h72.2");
            assert_eq!(r.cells.len(), 2);
        }

        /// The port's own check: a picture of the facade's dots and length is the page `make_page` takes.
        #[cfg(feature = "devices")]
        #[test]
        fn the_port_takes_every_size_the_facade_gives() {
            use crate::ports::dymo_cups::page::{Picture, make_page};
            let open = || Some(PpdFile::lw320());
            for g in page_sizes() {
                let (w, h) = (g.dots[0], g.dots[1]);
                let picture = Picture {
                    width: w,
                    height: h,
                    rgb: vec![255; (w * h * 3) as usize],
                };
                let page = make_page(&picture, Some(g.name), Some(g.length_mm), "", &open)
                    .unwrap_or_else(|e| panic!("{}: {e}", g.name));
                assert_eq!(
                    [page.header.cups_width, page.header.cups_height],
                    g.dots,
                    "{}",
                    g.name
                );
            }
        }
    }
}

/// The DYMO LabelWriter 330 (#232): its `PageSize` choices as the port's PPD code gives them (`lw330.ppd`), and
/// DYMO Connect's catalogue on them, as the 320's. DYMO Connect does not list the 330 either, so no
/// `ExcludedPapers` apply; every roll of the catalogue is on a page of `lw330.ppd` with the same text (the test
/// below).
pub mod lw330 {
    use super::{CatalogRoll, PageGeometry};
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::cups::ppd_lw330::{OPTIONS, SIZES};

    /// Every `PageSize` choice of `lw330.ppd`, in PPD order.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(PpdFile::lw330, OPTIONS, SIZES)
    }

    /// Every roll of the catalogue on the 330's pages, in its order.
    pub fn rolls() -> Vec<CatalogRoll> {
        super::catalogue_rolls(&page_sizes())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_catalogue_roll_is_on_a_page_of_the_330() {
            assert_eq!(page_sizes().len(), SIZES.len());
            let all = crate::ports::dymo_connect_lw450::ROLLS;
            let rolls = rolls();
            assert_eq!(rolls.len(), all.len());
            for r in &rolls {
                assert_eq!(r.page.text, Some(r.roll.paper), "{}", r.roll.sku);
            }
            // 11353 (S0722530): two labels, as on the 450
            let r = rolls.iter().find(|r| r.roll.sku == "S0722530").unwrap();
            assert_eq!(r.page.name, "w72h72.2");
            assert_eq!(r.cells.len(), 2);
        }

        /// The port's own check: a picture of the facade's dots and length is the page `make_page` takes.
        #[cfg(feature = "devices")]
        #[test]
        fn the_port_takes_every_size_the_facade_gives() {
            use crate::ports::dymo_cups::page::{Picture, make_page};
            let open = || Some(PpdFile::lw330());
            for g in page_sizes() {
                let (w, h) = (g.dots[0], g.dots[1]);
                let picture = Picture {
                    width: w,
                    height: h,
                    rgb: vec![255; (w * h * 3) as usize],
                };
                let page = make_page(&picture, Some(g.name), Some(g.length_mm), "", &open)
                    .unwrap_or_else(|e| panic!("{}: {e}", g.name));
                assert_eq!(
                    [page.header.cups_width, page.header.cups_height],
                    g.dots,
                    "{}",
                    g.name
                );
            }
        }
    }
}

/// The DYMO LabelWriter 300 (#216): its `PageSize` choices as the port's PPD code gives them (`lw300.ppd`), and
/// DYMO Connect's catalogue on them, as the 320's: DYMO Connect's `Papers.xml` lists the 300 in no printer group, so no `ExcludedPapers` apply. Only the rolls whose page is a choice of `lw300.ppd`
/// are kept (the test below).
pub mod lw300 {
    use super::{CatalogRoll, PageGeometry};
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::cups::ppd_lw300::{OPTIONS, SIZES};

    /// Every `PageSize` choice of `lw300.ppd`, in PPD order.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(PpdFile::lw300, OPTIONS, SIZES)
    }

    /// Every roll of the catalogue on the 300's pages, in its order.
    pub fn rolls() -> Vec<CatalogRoll> {
        super::catalogue_rolls(&page_sizes())
    }
}

/// The DYMO LabelWriter 310 (#216): its `PageSize` choices as the port's PPD code gives them (`lw310.ppd`), and
/// DYMO Connect's catalogue on them, as the 320's: DYMO Connect's `Papers.xml` lists the 310 in no printer group, so no `ExcludedPapers` apply. Only the rolls whose page is a choice of `lw310.ppd`
/// are kept (the test below).
pub mod lw310 {
    use super::{CatalogRoll, PageGeometry};
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::cups::ppd_lw310::{OPTIONS, SIZES};

    /// Every `PageSize` choice of `lw310.ppd`, in PPD order.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(PpdFile::lw310, OPTIONS, SIZES)
    }

    /// Every roll of the catalogue on the 310's pages, in its order.
    pub fn rolls() -> Vec<CatalogRoll> {
        super::catalogue_rolls(&page_sizes())
    }
}

/// The DYMO LabelWriter 315 (#216): its `PageSize` choices as the port's PPD code gives them (`lw315.ppd`), and
/// DYMO Connect's catalogue on them, as the 320's: DYMO Connect's `Papers.xml` lists the 315 in no printer group, so no `ExcludedPapers` apply. Only the rolls whose page is a choice of `lw315.ppd`
/// are kept (the test below).
pub mod lw315 {
    use super::{CatalogRoll, PageGeometry};
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::cups::ppd_lw315::{OPTIONS, SIZES};

    /// Every `PageSize` choice of `lw315.ppd`, in PPD order.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(PpdFile::lw315, OPTIONS, SIZES)
    }

    /// Every roll of the catalogue on the 315's pages, in its order.
    pub fn rolls() -> Vec<CatalogRoll> {
        super::catalogue_rolls(&page_sizes())
    }
}

/// The DYMO LabelWriter 4XL (#216): its `PageSize` choices as the port's PPD code gives them (`lw4xl.ppd`), and
/// DYMO Connect's catalogue on them, as the 320's: `Papers.xml:1196-1202` puts the 4XL in the 450's paper group `LabelWriter400` with `<ExcludedPapers />`. Only the rolls whose page is a choice of `lw4xl.ppd`
/// are kept (the test below).
pub mod lw4xl {
    use super::{CatalogRoll, PageGeometry};
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::cups::ppd_lw4xl::{OPTIONS, SIZES};

    /// Every `PageSize` choice of `lw4xl.ppd`, in PPD order.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(PpdFile::lw4xl, OPTIONS, SIZES)
    }

    /// Every roll of the catalogue on the 4XL's pages, in its order.
    pub fn rolls() -> Vec<CatalogRoll> {
        super::catalogue_rolls(&page_sizes())
    }
}

/// The Star TSP143IIILAN (#311): every `PageSize` choice of Star's `tsp143.ppd` (Star CUPS Driver 3.16.0), marked
/// as `star_cups::page::make_page` marks it (the PPD's defaults, no options, then `PageSize`). No catalogue: a
/// receipt roll has no labels on it.
pub mod tsp143 {
    use super::PageGeometry;
    use crate::ports::star_cups::{ppd_tsp143, tsp143_ppd};

    /// Every `PageSize` choice of `tsp143.ppd`, in PPD order.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(tsp143_ppd, ppd_tsp143::OPTIONS, ppd_tsp143::SIZES)
    }

    #[cfg(test)]
    mod tests {
        /// X72MMY60MM, the page printed on .154 (journal star-tsp143:0019): 575 x 479 dots; the default
        /// X72MMY200MM 575 x 1596 (`page.rs`); 19 X72MM choices.
        #[test]
        fn the_72_mm_pages() {
            let pages = super::page_sizes();
            let dots = |n: &str| pages.iter().find(|p| p.name == n).unwrap().dots;
            assert_eq!(dots("X72MMY60MM"), [575, 479]);
            assert_eq!(dots("X72MMY200MM"), [575, 1596]);
            assert_eq!(
                pages.iter().filter(|p| p.name.starts_with("X72MM")).count(),
                19
            );
        }
    }
}

/// The 300, 310, 315 and 4XL (#216): every choice of their PPDs is a page; a catalogue roll is kept exactly when
/// its page is a choice of the PPD, under the same text; and the port takes every page the facade gives.
#[cfg(test)]
mod width_models_tests {
    use super::*;
    use crate::ports::dymo_cups::cups::{ppd_lw4xl, ppd_lw300, ppd_lw310, ppd_lw315};

    type Model = (
        fn() -> PpdFile,
        fn() -> Vec<PageGeometry>,
        fn() -> Vec<CatalogRoll>,
        usize,
    );
    const MODELS: [Model; 4] = [
        (
            PpdFile::lw300,
            lw300::page_sizes,
            lw300::rolls,
            ppd_lw300::SIZES.len(),
        ),
        (
            PpdFile::lw310,
            lw310::page_sizes,
            lw310::rolls,
            ppd_lw310::SIZES.len(),
        ),
        (
            PpdFile::lw315,
            lw315::page_sizes,
            lw315::rolls,
            ppd_lw315::SIZES.len(),
        ),
        (
            PpdFile::lw4xl,
            lw4xl::page_sizes,
            lw4xl::rolls,
            ppd_lw4xl::SIZES.len(),
        ),
    ];

    #[test]
    fn a_catalogue_roll_is_kept_when_its_page_is_in_the_ppd() {
        for (_, pages, rolls, sizes) in MODELS {
            let pages = pages();
            assert_eq!(pages.len(), sizes);
            let rolls = rolls();
            let on_a_page = crate::ports::dymo_connect_lw450::ROLLS
                .iter()
                .filter(|r| pages.iter().any(|g| g.name == r.page_size))
                .count();
            assert_eq!(rolls.len(), on_a_page);
            for r in &rolls {
                assert_eq!(r.page.text, Some(r.roll.paper), "{}", r.roll.sku);
            }
        }
    }

    /// The port's own check: a picture of the facade's dots, by its name, is the page `make_page` takes.
    #[cfg(feature = "devices")]
    #[test]
    fn the_port_takes_every_size_the_facade_gives() {
        use crate::ports::dymo_cups::page::{Picture, make_page};
        for (ppd, pages, _, _) in MODELS {
            let open = || Some(ppd());
            for g in pages() {
                let (w, h) = (g.dots[0], g.dots[1]);
                let picture = Picture {
                    width: w,
                    height: h,
                    rgb: vec![255; (w * h * 3) as usize],
                };
                let page = make_page(&picture, Some(g.name), Some(g.length_mm), "", &open)
                    .unwrap_or_else(|e| panic!("{}: {e}", g.name));
                assert_eq!(
                    [page.header.cups_width, page.header.cups_height],
                    g.dots,
                    "{}",
                    g.name
                );
            }
        }
    }
}

/// DYMO Connect's catalogue (HS2b) on a PPD's pages: each roll on the page of its `PageSize` choice, its labels
/// in that page's raster. DYMO Connect gives the 450 and the 400 the same paper group (`Papers.xml`,
/// `PaperGroupId="LabelWriter400"`), each with its own `ExcludedPapers`; the 400's are taken out in [`lw400::rolls`].
fn catalogue_rolls(pages: &[PageGeometry]) -> Vec<CatalogRoll> {
    crate::ports::dymo_connect_lw450::ROLLS
        .iter()
        .filter_map(|roll| {
            let page = pages.iter().find(|g| g.name == roll.page_size)?.clone();
            let [left, _bottom, _right, top] = page.imageable_area;
            let top_margin = page.paper_dimension[1] - top;
            let dot = |pt: f32| pt * 300.0 / 72.0;
            let cells = roll
                .cells
                .iter()
                .map(|[x, y, w, h]| {
                    [
                        dot(x / 20.0 - left),
                        dot(y / 20.0 - top_margin),
                        dot(w / 20.0),
                        dot(h / 20.0),
                    ]
                })
                .collect();
            Some(CatalogRoll {
                roll: *roll,
                page,
                cells,
            })
        })
        .collect()
}

/// The DYMO LabelWriter 400 (#230): its `PageSize` choices as the port's PPD code gives them (`lw400.ppd`), and
/// DYMO Connect's catalogue on them, as the 450's.
pub mod lw400 {
    use super::{CatalogRoll, PageGeometry};
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::cups::ppd_lw400::{OPTIONS, SIZES};

    /// Every `PageSize` choice of `lw400.ppd`, in PPD order.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(PpdFile::lw400, OPTIONS, SIZES)
    }

    /// Every roll of the catalogue on the 400's pages, in its order, less the papers DYMO Connect excludes for
    /// the 400 ([`crate::ports::dymo_connect_lw400::EXCLUDED_PAPERS`]).
    pub fn rolls() -> Vec<CatalogRoll> {
        let excluded = crate::ports::dymo_connect_lw400::EXCLUDED_PAPERS;
        super::catalogue_rolls(&page_sizes())
            .into_iter()
            .filter(|r| !excluded.contains(&r.roll.paper))
            .collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_catalogue_roll_is_on_a_page_of_the_400() {
            assert_eq!(page_sizes().len(), SIZES.len());
            let rolls = rolls();
            let excluded = crate::ports::dymo_connect_lw400::EXCLUDED_PAPERS;
            let all = crate::ports::dymo_connect_lw450::ROLLS;
            let kept = all.iter().filter(|r| !excluded.contains(&r.paper)).count();
            assert_eq!(rolls.len(), kept);
            assert!(rolls.iter().all(|r| !excluded.contains(&r.roll.paper)));
            // the one page the two PPDs give apart (30321 Large Address): the 400's own
            let r = rolls.iter().find(|r| r.page.name == "w102h252").unwrap();
            // lw400.ppd: "4.32 4.32 98.40 234.96"; lw450.ppd: "4.32 3.84 98.40 234.48"
            assert_eq!(r.page.imageable_area, [4.32, 4.32, 98.40, 234.96]);
        }

        /// The port's own check: a picture of the facade's dots, by its name, is the page `make_page` takes.
        #[cfg(feature = "devices")]
        #[test]
        fn the_port_takes_every_size_the_facade_gives() {
            use crate::ports::dymo_cups::page::{Picture, make_page};
            let open = || Some(PpdFile::lw400());
            for g in page_sizes() {
                let (w, h) = (g.dots[0], g.dots[1]);
                let picture = Picture {
                    width: w,
                    height: h,
                    rgb: vec![255; (w * h * 3) as usize],
                };
                let page = make_page(&picture, Some(g.name), Some(g.length_mm), "", &open)
                    .unwrap_or_else(|e| panic!("{}: {e}", g.name));
                assert_eq!(
                    [page.header.cups_width, page.header.cups_height],
                    g.dots,
                    "{}",
                    g.name
                );
            }
        }
    }
}

/// The five LabelWriters whose own PPD is another's but for its names (#230;
/// `scripts/dymo-labelwriter-own-ppds-check.py`): their `PageSize` choices as the port's PPD code gives them, and
/// DYMO Connect's catalogue on them, by the `Papers.xml` `PrinterGroup` each is in: the 330 Turbo none (as the 330),
/// the 400 Turbo and the DUO Label the 400's (less its `ExcludedPapers`), the 450 Turbo and the 450 DUO Label the
/// 450's.
macro_rules! own_ppd {
    ($m:ident, $ppd:ident, $excluded:expr) => {
        pub mod $m {
            use super::{CatalogRoll, PageGeometry};
            use crate::ports::dymo_cups::cups::ppd::PpdFile;
            use crate::ports::dymo_cups::cups::$ppd::{OPTIONS, SIZES};

            /// Every `PageSize` choice of its PPD, in PPD order.
            pub fn page_sizes() -> Vec<PageGeometry> {
                super::page_sizes_of(PpdFile::$m, OPTIONS, SIZES)
            }

            /// Every roll of the catalogue on its pages, in its order, less the papers its group excludes.
            pub fn rolls() -> Vec<CatalogRoll> {
                let excluded: &[&str] = $excluded;
                super::catalogue_rolls(&page_sizes())
                    .into_iter()
                    .filter(|r| !excluded.contains(&r.roll.paper))
                    .collect()
            }
        }
    };
}
own_ppd!(lw330t, ppd_lw330t, &[]);
own_ppd!(
    lw400t,
    ppd_lw400t,
    crate::ports::dymo_connect_lw400::EXCLUDED_PAPERS
);
own_ppd!(lw450t, ppd_lw450t, &[]);
own_ppd!(lw450dl, ppd_lw450dl, &[]);
own_ppd!(
    lwduol,
    ppd_lwduol,
    crate::ports::dymo_connect_lw400::EXCLUDED_PAPERS
);

#[cfg(test)]
mod own_ppd_tests {
    use super::*;

    /// Each takes the rolls of the model whose PPD it follows, on the same pages (the PPDs differ only in their
    /// names, checked by the script).
    #[test]
    fn each_takes_the_rolls_of_the_ppd_it_follows() {
        assert_eq!(lw330t::rolls(), lw330::rolls());
        assert_eq!(lw400t::rolls(), lw400::rolls());
        assert_eq!(lwduol::rolls(), lw400::rolls());
        assert_eq!(lw450t::rolls(), lw450::rolls());
        assert_eq!(lw450dl::rolls(), lw450::rolls());
        // 57 PageSize choices in lw330t.ppd, 61 in the others
        assert_eq!(lw330t::page_sizes().len(), 57);
        for pages in [
            lw400t::page_sizes(),
            lw450t::page_sizes(),
            lw450dl::page_sizes(),
            lwduol::page_sizes(),
        ] {
            assert_eq!(pages.len(), 61);
        }
        // 30321 (w102h252): lw400t.ppd:294 and lwduol.ppd:294 "4.32 4.32 98.40 234.96";
        // lw450t.ppd:294 and lw450dl.ppd:294 "4.32 3.84 98.40 234.48"
        let area = |p: Vec<PageGeometry>| {
            p.into_iter()
                .find(|g| g.name == "w102h252")
                .unwrap()
                .imageable_area
        };
        assert_eq!(area(lw400t::page_sizes()), [4.32, 4.32, 98.40, 234.96]);
        assert_eq!(area(lwduol::page_sizes()), [4.32, 4.32, 98.40, 234.96]);
        assert_eq!(area(lw450t::page_sizes()), [4.32, 3.84, 98.40, 234.48]);
        assert_eq!(area(lw450dl::page_sizes()), [4.32, 3.84, 98.40, 234.48]);
    }

    /// The port's own check: a picture of the facade's dots, by its name, is the page `make_page` takes.
    #[cfg(feature = "devices")]
    #[test]
    fn the_port_takes_every_size_the_facade_gives() {
        use crate::ports::dymo_cups::page::{Picture, make_page};
        for (open, pages) in [
            (PpdFile::lw330t as fn() -> PpdFile, lw330t::page_sizes()),
            (PpdFile::lw400t, lw400t::page_sizes()),
            (PpdFile::lw450t, lw450t::page_sizes()),
            (PpdFile::lw450dl, lw450dl::page_sizes()),
            (PpdFile::lwduol, lwduol::page_sizes()),
        ] {
            let open = || Some(open());
            for g in pages {
                let (w, h) = (g.dots[0], g.dots[1]);
                let picture = Picture {
                    width: w,
                    height: h,
                    rgb: vec![255; (w * h * 3) as usize],
                };
                let page = make_page(&picture, Some(g.name), Some(g.length_mm), "", &open)
                    .unwrap_or_else(|e| panic!("{}: {e}", g.name));
                assert_eq!(
                    [page.header.cups_width, page.header.cups_height],
                    g.dots,
                    "{}",
                    g.name
                );
            }
        }
    }
}

/// The DYMO LabelWriter 450: its `PageSize` choices as the port's PPD code gives them.
pub mod lw450 {
    pub use super::{CatalogRoll, PageGeometry};
    use crate::ports::dymo_cups::cups::options::CupsOption;
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::cups::ppd_lw450::{OPTIONS, SIZES};

    /// The job's label length in mm of a `PageSize` choice: its `PaperDimension` length, in points, to mm,
    /// rounded (ours, W2). Moved here from `page.rs` (HS1); the port uses it from here.
    pub fn length_mm(length_pt: f32) -> u32 {
        (length_pt as f64 * 25.4 / 72.0).round() as u32
    }

    /// The PPD marked as `ppdMarkDefaults` and the options give it (`CupsFilter.h:225-238`). Moved here
    /// from `page.rs` (HS1); the port uses it from here.
    pub fn marked_ppd(
        open: &dyn Fn() -> Option<PpdFile>,
        options: &[CupsOption],
    ) -> Result<PpdFile, String> {
        let mut ppd = open().ok_or("no PPD")?;
        ppd.mark_defaults();
        for o in options {
            ppd.mark_option(&o.name, &o.value);
        }
        ppd.cups_mark_options(options);
        Ok(ppd)
    }

    /// Every `PageSize` choice, in PPD order, marked as the port marks it for a job of that size.
    pub fn page_sizes() -> Vec<PageGeometry> {
        super::page_sizes_of(PpdFile::lw450, OPTIONS, SIZES)
    }

    /// Every roll of the catalogue, in its order.
    pub fn rolls() -> Vec<CatalogRoll> {
        super::catalogue_rolls(&page_sizes())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_catalogue_roll_has_its_ppd_page_and_labels() {
            let rolls = rolls();
            assert_eq!(rolls.len(), crate::ports::dymo_connect_lw450::ROLLS.len());
            assert!(rolls.iter().all(|r| !r.cells.is_empty()));
            let r = rolls.iter().find(|r| r.roll.sku == "S0722530").unwrap();
            assert_eq!(r.page.name, "w72h72.2");
            assert_eq!(r.cells.len(), 2, "two labels side by side");
            assert_eq!(r.cells[0][2], r.cells[1][2]);
        }

        #[test]
        fn every_page_size_of_the_ppd_is_there() {
            let sizes = page_sizes();
            assert_eq!(sizes.len(), SIZES.len());
            let names: Vec<_> = sizes.iter().map(|s| s.name).collect();
            let ppd: Vec<_> = SIZES.iter().map(|s| s.name).collect();
            assert_eq!(names, ppd);
        }

        /// The port's own check: a picture of the facade's dots and length is the page `make_page` takes.
        #[cfg(feature = "devices")]
        #[test]
        fn the_port_takes_every_size_the_facade_gives() {
            use crate::ports::dymo_cups::page::{Picture, make_page};
            let open = || Some(PpdFile::lw450());
            for g in page_sizes() {
                let (w, h) = (g.dots[0], g.dots[1]);
                let picture = Picture {
                    width: w,
                    height: h,
                    rgb: vec![255; (w * h * 3) as usize],
                };
                match make_page(&picture, None, Some(g.length_mm), "", &open) {
                    Ok(page) => assert_eq!(
                        [page.header.cups_width, page.header.cups_height],
                        g.dots,
                        "{}",
                        g.name
                    ),
                    // a length shared by different pages of the same dots: the port refuses it as ambiguous
                    Err(e) => assert!(e.starts_with("several labels"), "{}: {e}", g.name),
                }
            }
        }
    }
}

/// W2b (proxy, 2026-11-17): a job that names its PageSize choice gets exactly that page.
#[cfg(all(test, feature = "devices"))]
mod named_page_tests {
    use super::lw450::page_sizes;
    use crate::ports::dymo_cups::cups::ppd::PpdFile;
    use crate::ports::dymo_cups::page::{Picture, make_page};

    fn blank(w: u32, h: u32) -> Picture {
        Picture {
            width: w,
            height: h,
            rgb: vec![255; (w * h * 3) as usize],
        }
    }

    #[test]
    fn the_three_address_rolls_by_name() {
        let open = || Some(PpdFile::lw450());
        for name in ["w79h252", "w79h252.1", "w79h252.2"] {
            let g = page_sizes().into_iter().find(|g| g.name == name).unwrap();
            // by length the port cannot tell them apart in this PPD
            let by_length = make_page(
                &blank(g.dots[0], g.dots[1]),
                None,
                Some(g.length_mm),
                "",
                &open,
            );
            assert!(
                by_length.unwrap_err().starts_with("several labels"),
                "{name}"
            );
            let page = make_page(
                &blank(g.dots[0], g.dots[1]),
                Some(name),
                Some(g.length_mm),
                "",
                &open,
            )
            .unwrap();
            assert_eq!(page.header.cups_page_size_name, name);
            assert_eq!([page.header.cups_width, page.header.cups_height], g.dots);
        }
    }

    #[test]
    fn an_unknown_name_or_a_wrong_picture_fails() {
        let open = || Some(PpdFile::lw450());
        let err = make_page(&blank(271, 254), Some("w1h1"), None, "", &open).unwrap_err();
        assert_eq!(err, "no PageSize w1h1 in the PPD");
        // the name is not overridden by the length, and the picture must be its raster
        assert!(make_page(&blank(272, 254), Some("w72h72"), Some(25), "", &open).is_err());
    }

    #[test]
    fn a_job_without_a_name_keeps_the_length_rule() {
        let open = || Some(PpdFile::lw450());
        let page = make_page(&blank(271, 254), None, Some(25), "", &open).unwrap();
        assert_eq!(
            [page.header.cups_width, page.header.cups_height],
            [271, 254]
        );
    }
}
