#!/usr/bin/env python3
"""The DYMO LabelWriter Twin Turbo and 450 Twin Turbo on the LabelWriter stack: mechanical checks
(docs/audits/dymo-labelwriter-twin-turbo.md, #217).

Both take DYMO's CUPS driver 1.4.0 (the filter `raster2dymolw`, class `CLabelWriterDriverTwinTurbo`,
raster2dymolw.cpp:78-91) with DYMO Connect 1.6.4.18's `lwtt.ppd` / `lw450tt.ppd` (the pairing the 450 has).
The code that does the work is the 450's (scripts/dymo-labelwriter-450-check.py), run once per PPD:

  gen    writes crates/engine/src/ports/dymo_cups/cups/ppd_lwtt.rs and ppd_lw450tt.rs from the PPDs
  check  regenerates them in memory and fails if a file on disk differs, and checks in the driver's own
         source and the PPDs what the Twin Turbo port relies on (the dispatch, the class, the roll)
  proof  builds DYMO's real raster2dymolw, makes the pages with libcups on each PPD and compares what the
         real filter writes with what the port writes, for every `InputSlot` choice (needs `cargo build -p
         maker-connect-engine --example dymo_cups_proof`)

Run with `python3 -I`. Standard library only."""
import importlib.util, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))


def load(stem, name, uri, resolutions):
    spec = importlib.util.spec_from_file_location("lw450check_" + stem, os.path.join(HERE, "dymo-labelwriter-450-check.py"))
    lw = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(lw)
    lw.PPD = os.path.join(lw.ROOT, "reference", "dymo-connect-1.6.4.18", "ppd", stem + ".ppd")
    lw.PPD_NAME = f"reference/dymo-connect-1.6.4.18/ppd/{stem}.ppd"
    lw.OUT = os.path.join(lw.ROOT, "crates", "engine", "src", "ports", "dymo_cups", "cups", f"ppd_{stem}.rs")
    lw.STEM = stem
    lw.GEN = "dymo-labelwriter-twin-turbo"
    lw.DESC = name
    lw.MODEL = stem
    lw.URI = uri
    lw.NAME = name
    # The 450's cases with the resolution the PPD has, then every InputSlot choice (lwtt.ppd:627-632,
    # lw450tt.ppd:633-638), the same choice in lower case (strcasecmp), a value that is no choice of the PPD
    # (not marked: the default stays), and the roll with other options.
    hi = "Resolution=300x600dpi" if "300x600dpi" in resolutions else "Resolution=300dpi"
    lw.CASES = [
        ("default size, defaults (InputSlot Auto), status TOF", "w167h288", "", "02" * 32, uri),
        ("default size, defaults, not local (no status)", "w167h288", "", None, "ipp://printer/queue"),
        ("1 in x 1 in, defaults", "w72h72", "", "02" * 32, uri),
        ("jewelry 154x64, NLL", "w154h64", "DymoHalftoning=NLL", "02" * 32, uri),
        ("shipping, Default (1 bit)", "w167h288", "DymoHalftoning=Default", "02" * 32, uri),
        ("address, Dark and Graphics", "w79h252", "DymoPrintDensity=Dark DymoPrintQuality=Graphics", "02" * 32, uri),
        ("light density, " + hi, "w72h154", "DymoPrintDensity=Light " + hi, "02" * 32, uri),
        ("continuous, wide", "w154h792", "", "02" * 32, uri),
        ("medium density, no URI set", "w54h144", "DymoPrintDensity=Medium", "02" * 32, None),
        ("no printer: the back channel never answers", "w72h72", "", None, uri),
        ("noise, ErrorDiffusion", "w79h252", "", "02" * 32, uri),
        ("noise, NLL", "w72h154", "DymoHalftoning=NLL", "02" * 32, uri),
        ("roll Auto", "w167h288", "InputSlot=Auto", "02" * 32, uri),
        ("roll Left", "w167h288", "InputSlot=Left", "02" * 32, uri),
        ("roll Right", "w167h288", "InputSlot=Right", "02" * 32, uri),
        ("roll left (lower case)", "w79h252", "InputSlot=left", "02" * 32, uri),
        ("roll not a choice of the PPD", "w79h252", "InputSlot=Middle", "02" * 32, uri),
        ("roll Right, not local (no status)", "w72h72", "InputSlot=Right", None, "ipp://printer/queue"),
        ("roll Left, continuous, NLL", "w154h792", "InputSlot=Left DymoHalftoning=NLL", "02" * 32, uri),
        ("roll Right, Dark and Graphics", "w79h252", "InputSlot=Right DymoPrintDensity=Dark DymoPrintQuality=Graphics", "02" * 32, uri),
    ]
    return lw


MODELS = [
    load("lwtt", "LabelWriter Twin Turbo", "usb://DYMO/LabelWriter%20Twin%20Turbo", ["300dpi"]),
    load("lw450tt", "LabelWriter 450 Twin Turbo", "usb://DYMO/LabelWriter%20450%20Twin%20Turbo", ["300dpi", "300x600dpi"]),
]


def check_driver_source(lw):
    """What makes the PPD take `CLabelWriterDriverTwinTurbo`, and what the class and its initializers do,
    found in the driver's own source and the PPD."""
    def src(p):
        return open(os.path.join(lw.REF, p), encoding="latin-1").read()
    fails = []
    main = src("src/lw/raster2dymolw.cpp")
    drv = src("src/lw/LabelWriterDriver.cpp")
    hdr = src("src/lw/LabelWriterDriver.h")
    lwf = src("src/lw/CupsFilterLabelWriter.cpp")
    mon = src("src/lw/LabelWriterLanguageMonitor.cpp")
    model, options, sizes, reasons = lw.parse_ppd()
    name = model[0]
    if name != "DYMO " + lw.NAME:
        fails.append(f"{lw.STEM}: the PPD's ModelName is {name!r}")
    # the first list (:78-79) takes the Twin Turbo class with the monitor
    m = re.search(r'if \((!strcasecmp\(ppd->modelname, "[^"]+"\)\s*(\|\|\s*)?)+\)\s*\{\s*if \(IsBackchannelSupported\(\)\)\s*\{\s*CCupsFilter<CLabelWriterDriverTwinTurbo, CDriverInitializerLabelWriterTwinTurboWithLM, CLabelWriterLanguageMonitor> Filter;', main)
    if not m:
        fails.append("no list in raster2dymolw.cpp takes CLabelWriterDriverTwinTurbo with the monitor")
    elif f'"{name}"' not in m.group(0):
        fails.append(f"{lw.STEM}: the model name is not in the CLabelWriterDriverTwinTurbo list")
    if "class CLabelWriterDriverTwinTurbo: public CLabelWriterDriver400" not in hdr:
        fails.append("CLabelWriterDriverTwinTurbo does not derive from CLabelWriterDriver400")
    # of the virtuals, the class overrides only its dtor and StartDoc
    body = hdr[hdr.index("class CLabelWriterDriverTwinTurbo"):]
    body = body[:body.index("};")]
    if re.findall(r"virtual (?:void )?(~?\w+)\(", body) != ["~CLabelWriterDriverTwinTurbo", "StartDoc"]:
        fails.append("the Twin Turbo's virtuals are not its dtor and StartDoc")
    if not re.search(r"CLabelWriterDriver400\(Environment\), Roll_\(rtAuto\)", drv):
        fails.append("the Twin Turbo's ctor does not start with Roll_(rtAuto)")
    if not re.search(r"CLabelWriterDriverTwinTurbo::StartDoc\(\)\s*\{\s*CLabelWriterDriver400::StartDoc\(\);\s*SendRollSelect\(Roll_\);\s*\}", drv):
        fails.append("CLabelWriterDriverTwinTurbo::StartDoc is not the 400's then SendRollSelect(Roll_)")
    # the initializer: InputSlot Left/Right, else Auto; the WithLM one gives the roll to the monitor
    if re.findall(r'strcasecmp\(choice->choice, "(Left|Right)"\)', lwf) != ["Left", "Right"]:
        fails.append("the InputSlot choices matched are not Left/Right")
    if 'ppdFindMarkedChoice(ppd, "InputSlot")' not in lwf or 'WARNING: unable to get InputSlot choice' not in lwf:
        fails.append("the Twin Turbo initializer does not read InputSlot as ported")
    if "LM.SetRoll(Driver.GetRoll());" not in lwf:
        fails.append("the WithLM Twin Turbo initializer does not give the roll to the monitor")
    if not re.search(r"if \(RollUsed_\)\s*SynchronizeRoll\(\);", mon):
        fails.append("the monitor's StartDoc does not synchronize the roll")
    # the PPD: InputSlot Auto/Left/Right, default Auto; no ManualFeed, no RequiresPageRegion, a cupsFilter
    # (what ppd_handle_media, ppd-emit.c:1177-1188, decides on: the PageSize code)
    slot = [o for o in options if o[0] == "InputSlot"]
    if not slot or [c[0] for c in slot[0][4]] != ["Auto", "Left", "Right"] or slot[0][2] != "Auto":
        fails.append(f"{lw.STEM}: InputSlot is not Auto/Left/Right with the default Auto")
    text = open(lw.PPD, encoding="latin-1").read()
    if "ManualFeed" in text or "RequiresPageRegion" in text or "*cupsFilter:" not in text:
        fails.append(f"{lw.STEM}: ManualFeed or RequiresPageRegion present, or no cupsFilter (ppd_handle_media)")
    return fails


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "check"
    ok = True
    for lw in MODELS:
        if cmd == "proof":
            print(f"== {lw.STEM}.ppd")
            ok = lw.proof() == 0 and ok
            continue
        text = lw.generate()
        if cmd == "gen":
            open(lw.OUT, "w").write(text)
            print("wrote", lw.OUT)
            continue
        on_disk = open(lw.OUT).read() if os.path.exists(lw.OUT) else ""
        if on_disk != text:
            print(f"FAIL: ppd_{lw.STEM}.rs differs from what {lw.STEM}.ppd gives (run gen)")
            ok = False
        else:
            print(f"ok: ppd_{lw.STEM}.rs is what {lw.STEM}.ppd gives")
        fails = check_driver_source(lw)
        for f in fails:
            print("FAIL:", f)
            ok = False
        if not fails:
            print(f"ok: the driver's source and {lw.STEM}.ppd hold what makes it take CLabelWriterDriverTwinTurbo")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
