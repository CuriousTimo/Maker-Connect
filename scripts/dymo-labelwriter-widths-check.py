#!/usr/bin/env python3
"""The LabelWriters with another print width (#216, #232 step 3): 300, 310, 315, SE450 and 4XL on the LabelWriter
stack, mechanical checks (docs/audits/dymo-labelwriter-widths.md).

Each takes DYMO's CUPS driver 1.4.0 (the filter `raster2dymolw`) with its PPD from DYMO Connect 1.6.4.18
(`reference/dymo-connect-1.6.4.18/ppd/<stem>.ppd`). The code that does the work is the 450's
(scripts/dymo-labelwriter-450-check.py), run here once per PPD:

  gen    writes crates/engine/src/ports/dymo_cups/cups/ppd_<stem>.rs from each PPD
  check  regenerates them in memory and fails if a file on disk differs; checks in the driver's own source the
         class (raster2dymolw.cpp:78-123) and the width (CupsFilterLabelWriter.cpp:66-75) of each, and that the
         hub profile's `head_dots` is that width x 8 and its `dpi` the PPD's `*DefaultResolution`
  proof  builds DYMO's real raster2dymolw, makes the pages with libcups on each PPD and compares what the real
         filter writes with what the port writes (needs `cargo build -p maker-connect-engine --example
         dymo_cups_proof`); `proof <stem>` for one PPD

Run with `python3 -I`. Standard library only."""
import importlib.util, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))


def load(stem, desc, uri):
    """A fresh copy of the 450's checker, set to one PPD."""
    spec = importlib.util.spec_from_file_location("lw450check_" + stem, os.path.join(HERE, "dymo-labelwriter-450-check.py"))
    lw = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(lw)
    lw.PPD = os.path.join(lw.ROOT, "reference", "dymo-connect-1.6.4.18", "ppd", stem + ".ppd")
    lw.PPD_NAME = f"reference/dymo-connect-1.6.4.18/ppd/{stem}.ppd"
    lw.OUT = os.path.join(lw.ROOT, "crates", "engine", "src", "ports", "dymo_cups", "cups", f"ppd_{stem}.rs")
    lw.STEM = stem
    lw.GEN = "dymo-labelwriter-widths"
    lw.DESC = desc
    lw.MODEL = stem
    lw.URI = uri
    return lw


T = "02" * 32  # status TOF on the back channel

# The 450's cases on each PPD's own pages, plus its widest pages (the head's width: the label as wide as the
# head, and wider, where the PPD has one).
def cases_300(uri):
    return [
        ("default size, defaults, status TOF", "w79h252", "", T, uri),
        ("default size, defaults, not local (no status)", "w79h252", "", None, "ipp://printer/queue"),
        ("1 in x 1 in, defaults", "w72h72", "", T, uri),
        ("return address 54x144, NLL", "w54h144", "DymoHalftoning=NLL", T, uri),
        ("address, Default (1 bit)", "w79h252", "DymoHalftoning=Default", T, uri),
        ("address, Dark and Graphics", "w79h252", "DymoPrintDensity=Dark DymoPrintQuality=Graphics", T, uri),
        ("light density, 300 dpi", "w72h154", "DymoPrintDensity=Light Resolution=300dpi", T, uri),
        ("continuous, narrow", "w102h792", "", T, uri),
        ("medium density, no URI set", "w54h144", "DymoPrintDensity=Medium", T, None),
        ("no printer: the back channel never answers", "w72h72", "", None, uri),
        ("widest page (audio cassette 118x252)", "w118h252.1", "", T, uri),
        ("widest page, NLL", "w118h252.1", "DymoHalftoning=NLL", T, uri),
        ("noise, ErrorDiffusion", "w79h252", "", T, uri),
        ("noise, NLL", "w72h154", "DymoHalftoning=NLL", T, uri),
        ("noise, Default (1 bit)", "w102h252", "DymoHalftoning=Default", T, uri),
        ("noise, widest page", "w118h252.1", "", T, uri),
    ]


def cases_se450(uri):
    return [
        ("default size, defaults, status TOF", "w167h288", "", T, uri),
        ("default size, defaults, not local (no status)", "w167h288", "", None, "ipp://printer/queue"),
        ("1 in x 1 in, defaults", "w72h72", "", T, uri),
        ("jewelry 154x64, NLL", "w154h64", "DymoHalftoning=NLL", T, uri),
        ("shipping, Default (1 bit)", "w167h288", "DymoHalftoning=Default", T, uri),
        ("address, Dark and Graphics", "w79h252", "DymoPrintDensity=Dark DymoPrintQuality=Graphics", T, uri),
        ("light density, 203 dpi", "w72h154", "DymoPrintDensity=Light Resolution=203dpi", T, uri),
        ("203x138 dpi", "w72h154", "Resolution=203x138dpi", T, uri),
        ("continuous, wide", "w154h792", "", T, uri),
        ("medium density, no URI set", "w54h144", "DymoPrintDensity=Medium", T, None),
        ("no printer: the back channel never answers", "w72h72", "", None, uri),
        ("as wide as the head (badge card 176x292)", "w176h292", "", T, uri),
        ("wider than the head (name badge 167x288)", "w167h288.1", "", T, uri),
        ("noise, wider than the head (PC postage EPS)", "w167h756", "", T, uri),
        ("noise, ErrorDiffusion", "w79h252", "", T, uri),
        ("noise, NLL", "w72h154", "DymoHalftoning=NLL", T, uri),
        ("noise, Default (1 bit)", "w162h90", "DymoHalftoning=Default", T, uri),
    ]


def cases_4xl(uri):
    return [
        ("default size (4 in x 6 in), defaults, status TOF", "w296h452", "", T, uri),
        ("default size, defaults, not local (no status)", "w296h452", "", None, "ipp://printer/queue"),
        ("1 in x 1 in, defaults", "w72h72", "", T, uri),
        ("jewelry 154x64, NLL", "w154h64", "DymoHalftoning=NLL", T, uri),
        ("address horizontal (cupsInteger0 44)", "w252h77", "", T, uri),
        ("shipping horizontal (cupsInteger0 33), Default (1 bit)", "w288h167", "DymoHalftoning=Default", T, uri),
        ("address, Dark and Graphics", "w79h252", "DymoPrintDensity=Dark DymoPrintQuality=Graphics", T, uri),
        ("light density, 300 dpi", "w72h154", "DymoPrintDensity=Light Resolution=300dpi", T, uri),
        ("continuous, wide", "w154h792", "", T, uri),
        ("as wide as the head (banner, 4 in)", "w308h7680", "", T, uri),
        ("medium density, no URI set", "w54h144", "DymoPrintDensity=Medium", T, None),
        ("no printer: the back channel never answers", "w72h72", "", None, uri),
        ("noise, ErrorDiffusion (4 in x 6 in)", "w296h452", "", T, uri),
        ("noise, NLL", "w72h154", "DymoHalftoning=NLL", T, uri),
        ("noise, Default (1 bit)", "w162h90", "DymoHalftoning=Default", T, uri),
    ]


# stem, description, `*ModelName`, the class list it is in ("400" or None: the last else), its width in bytes,
# its URI, its hub profile (None: none yet), its cases
MODELS = [
    ("lw300", "LabelWriter 300", "DYMO LabelWriter 300", None, 58, "usb://DYMO/LabelWriter%20300", "labelwriter-300", cases_300),
    ("lw310", "LabelWriter 310", "DYMO LabelWriter 310", None, 58, "usb://DYMO/LabelWriter%20310", "labelwriter-310", cases_300),
    ("lw315", "LabelWriter 315", "DYMO LabelWriter 315", None, 58, "usb://DYMO/LabelWriter%20315", "labelwriter-315", cases_300),
    ("se450", "LabelWriter SE450", "DYMO LabelWriter SE450", None, 56, "usb://DYMO/LabelWriter%20SE450", None, cases_se450),
    ("lw4xl", "LabelWriter 4XL", "DYMO LabelWriter 4XL", "400", 156, "usb://DYMO/LabelWriter%204XL", "labelwriter-4xl", cases_4xl),
]


def check_driver_source(lw, name, cls, width, profile):
    def src(p):
        return open(os.path.join(lw.REF, p), encoding="latin-1").read()
    fails = []
    main = src("src/lw/raster2dymolw.cpp")
    lwf = src("src/lw/CupsFilterLabelWriter.cpp")
    model, options, sizes, reasons = lw.parse_ppd()
    if model[0] != name:
        fails.append(f"{lw.STEM}: the PPD's ModelName is {model[0]!r}")
    # the class: the 400/450 list (:92-98) takes CLabelWriterDriver400; a name in no list takes the last else
    # (:111-123), CLabelWriterDriver
    m = re.search(r'else if \((!strcasecmp\(ppd->modelname, "[^"]+"\)\s*(\|\|\s*)?)+\)\s*\{\s*if \(IsBackchannelSupported\(\)\)\s*\{\s*CCupsFilter<CLabelWriterDriver400, CDriverInitializerLabelWriterWithLM, CLabelWriterLanguageMonitor> Filter;', main)
    listed = re.findall(r'strcasecmp\(ppd->modelname, "([^"]+)"\)', main)
    if cls == "400":
        if not m or f'"{name}"' not in m.group(0):
            fails.append(f"{lw.STEM}: {name} is not in the CLabelWriterDriver400 list")
    else:
        if name in listed:
            fails.append(f"{lw.STEM}: {name} is in a list of raster2dymolw.cpp")
        last_else = main[[x.start() for x in re.finditer(r"\n    else\n    \{\n      if \(IsBackchannelSupported\(\)\)", main)][-1]:]
        if "CCupsFilter<CLabelWriterDriver, CDriverInitializerLabelWriterWithLM, CLabelWriterLanguageMonitor> Filter;" not in last_else:
            fails.append("the last else of raster2dymolw.cpp does not take CLabelWriterDriver with the monitor")
    # the width: the `if` of CupsFilterLabelWriter.cpp that names the model sets it
    widths = {}
    for block in re.finditer(r'if \(((?:\s*(?:\|\|)?\s*!strcasecmp\(ppd->modelname, "[^"]+"\))+)\)\s*Driver\.SetMaxPrintWidth\((\d+)\);', lwf):
        for n in re.findall(r'"([^"]+)"', block.group(1)):
            widths[n] = int(block.group(2))
    if widths.get(name) != width:
        fails.append(f"{lw.STEM}: CupsFilterLabelWriter.cpp gives {name} the width {widths.get(name)}, not {width}")
    # the hub profile: head_dots = the width in bytes x 8, dpi = the PPD's *DefaultResolution
    if profile:
        toml = open(os.path.join(lw.ROOT, "profiles", "dymo", profile + ".toml")).read()
        hd = re.search(r"^head_dots = (\d+)", toml, re.M)
        if not hd or int(hd.group(1)) != width * 8:
            fails.append(f"{profile}.toml: head_dots is not {width} x 8 = {width * 8}")
        res = [o for o in options if o[0] == "Resolution"][0]
        dpi = re.search(r"^dpi = (\d+)", toml, re.M)
        if not dpi or res[2] != dpi.group(1) + "dpi":
            fails.append(f"{profile}.toml: dpi is not the PPD's *DefaultResolution {res[2]}")
    return fails


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "check"
    only = sys.argv[2] if len(sys.argv) > 2 else None
    ok = True
    for stem, desc, name, cls, width, uri, profile, cases in MODELS:
        if only and stem != only:
            continue
        lw = load(stem, desc, uri)
        lw.CASES = cases(uri)
        if cmd == "proof":
            print(f"== {stem}")
            ok = lw.proof() == 0 and ok
            continue
        text = lw.generate()
        if cmd == "gen":
            open(lw.OUT, "w").write(text)
            print("wrote", lw.OUT)
            continue
        on_disk = open(lw.OUT).read() if os.path.exists(lw.OUT) else ""
        if on_disk != text:
            print(f"FAIL: ppd_{stem}.rs differs from what {stem}.ppd gives (run gen)")
            ok = False
        else:
            print(f"ok: ppd_{stem}.rs is what {stem}.ppd gives")
        fails = check_driver_source(lw, name, cls, width, profile)
        for f in fails:
            print("FAIL:", f)
            ok = False
        if not fails:
            print(f"ok: {name}: {'CLabelWriterDriver400' if cls else 'CLabelWriterDriver'}, width {width} bytes" + (f", {profile}.toml head_dots {width * 8}" if profile else ""))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
