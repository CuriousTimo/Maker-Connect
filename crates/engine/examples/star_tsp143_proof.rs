//! The proof's side of the Star TSP143 port (`scripts/star-tsp143-audit-check.py proof`): the port's page
//! and `rastertostar` on a PNG, written out so the script can run Star's own `rastertostar` on the same
//! page and compare. Not part of the agent.
//!
//! `star_tsp143_proof PNG OPTIONS OUT_DIR`: OPTIONS as CUPS's `-o` (argv[5]); `PageSize=` in them chooses
//! the page.

use maker_connect_engine::ports::dymo_cups::cups::raster::CupsRaster;
use maker_connect_engine::ports::dymo_cups::stderr;
use maker_connect_engine::ports::star_cups::{page, ppd_tsp143, rastertostar, tsp143_ppd};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (png, options, out) = (&a[1], &a[2], &a[3]);
    let picture = page::decode_png(std::path::Path::new(png)).unwrap();
    let page = match page::make_page(&picture, None, options, &tsp143_ppd) {
        Ok(p) => p,
        Err(why) => {
            std::fs::write(format!("{out}/ours.page-error"), why).unwrap();
            return;
        }
    };
    let h = &page.header;
    std::fs::write(
        format!("{out}/ours.header"),
        format!(
            "name={} width={} height={} bpl={} bpp={} bpc={} space={} order={} pagesize={},{} hwres={},{} copies={}\n",
            h.cups_page_size_name, h.cups_width, h.cups_height, h.cups_bytes_per_line, h.cups_bits_per_pixel,
            h.cups_bits_per_color, h.cups_color_space, h.cups_color_order, h.page_size[0], h.page_size[1],
            h.hw_resolution[0], h.hw_resolution[1], h.num_copies
        ),
    )
    .unwrap();
    stderr::start(None);
    let argv: Vec<String> = ["rastertostar", "1", "maker-connect", "proof", "1", options]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut bytes = Vec::new();
    let status = rastertostar::main(&mut bytes, &argv, CupsRaster::open(vec![page]), &|| {
        (tsp143_ppd(), ppd_tsp143::MODEL_NUMBER)
    })
    .unwrap();
    std::fs::write(format!("{out}/ours.bin"), &bytes).unwrap();
    std::fs::write(format!("{out}/ours.err"), stderr::take().concat()).unwrap();
    std::fs::write(format!("{out}/ours.status"), format!("{status}\n")).unwrap();
}
