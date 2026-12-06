#!/usr/bin/env python3
"""Five more LabelWriters, each with its own PPD on the LabelWriter stack (#232 step 2, #230): mechanical checks
(docs/audits/dymo-labelwriter-own-ppds.md).

DYMO Connect 1.6.4.18's lw330t.ppd, lw400t.ppd, lw450t.ppd, lw450dl.ppd and lwduol.ppd with DYMO's CUPS driver 1.4.0
(the filter `raster2dymolw`). No driver code is new: the code that does the work is the 450's
(scripts/dymo-labelwriter-450-check.py), run here once per PPD:

  gen    writes crates/engine/src/ports/dymo_cups/cups/ppd_<stem>.rs from reference/dymo-connect-1.6.4.18/ppd/<stem>.ppd
  check  regenerates them in memory and fails if a file on disk differs; checks that each PPD differs from the done
         PPD it follows (`BASE`) only in lines nothing reads, the driver class its `*ModelName` takes
         (raster2dymolw.cpp:78-123), its width, and its group in DYMO Connect's Papers.xml
  proof  builds DYMO's real raster2dymolw and compares, per PPD, what it writes with what the port writes (needs
         `cargo build -p maker-connect-engine --example dymo_cups_proof`)

Run with `python3 -I`. Standard library only."""
import difflib, importlib.util, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
PPD_DIR = os.path.join(ROOT, "reference", "dymo-connect-1.6.4.18", "ppd")
CUPS = os.path.join(ROOT, "reference", "cups-2.4.20", "cups")

# stem, the done PPD it follows, its class in raster2dymolw.cpp ("400": the 400/450 list :92-98; "base": the last
# `else` :111-123), the driver name whose Papers.xml PrinterGroup it shares (None: in no group)
MODELS = [
    ("lw330t", "lw330", "base", None),
    ("lw400t", "lw400", "400", "DYMO LabelWriter 400"),
    ("lw450t", "lw450", "400", "DYMO LabelWriter 450"),
    ("lw450dl", "lw450", "400", "DYMO LabelWriter 450"),
    ("lwduol", "lw400", "400", "DYMO LabelWriter 400"),
]

# The only lines in which a PPD may differ from its base: its names, its comments, and two keywords no code here
# reads (`check_unread_keywords`).
ALLOWED = re.compile(r'^(\*% \$Id: |\*%  End of "\$Id: |\*% Copyright \(C\) \d+ Sanford L\.P\.$|\*PCFileName:|\*Product:|'
                     r'\*ModelName:|\*NickName:|\*ShortNickName:|\*APPrinterIconPath:|\*VariablePaperSize: |'
                     r'\*RequiresPageRegion |$)')


def lw_for(stem):
    """The 450's checker, set to one PPD (a fresh module each time)."""
    spec = importlib.util.spec_from_file_location("lw450check_" + stem, os.path.join(HERE, "dymo-labelwriter-450-check.py"))
    lw = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(lw)
    base_uri = lw.URI
    lw.PPD = os.path.join(PPD_DIR, stem + ".ppd")
    lw.PPD_NAME = f"reference/dymo-connect-1.6.4.18/ppd/{stem}.ppd"
    lw.OUT = os.path.join(ROOT, "crates", "engine", "src", "ports", "dymo_cups", "cups", f"ppd_{stem}.rs")
    lw.STEM = stem
    lw.GEN = "dymo-labelwriter-own-ppds"
    model = lw.parse_ppd()[0][0]
    lw.DESC = model.replace("DYMO ", "", 1)
    lw.MODEL = stem
    lw.URI = "usb://DYMO/" + lw.DESC.replace(" ", "%20")
    res = [o for o in lw.parse_ppd()[1] if o[0] == "Resolution"][0]
    has_600 = "300x600dpi" in [c[0] for c in res[4]]
    cases = []
    for title, size, opts, status, uri in lw.CASES:
        if "300x600dpi" in opts and not has_600:
            # as the 320's, 330's and 400's checkers: the PPD has only 300dpi
            title, opts = "light density, 300 dpi", opts.replace("300x600dpi", "300dpi")
        cases.append((title, size, opts, status, lw.URI if uri == base_uri else uri))
    lw.CASES = cases
    return lw


def lines(stem):
    return open(os.path.join(PPD_DIR, stem + ".ppd"), encoding="latin-1").read().split("\n")


def check_against_base(stem, base):
    """Every line that differs from the base PPD is one ALLOWED; so every option, page and value is the base's."""
    fails = []
    for tag, i1, i2, j1, j2 in difflib.SequenceMatcher(None, lines(base), lines(stem), autojunk=False).get_opcodes():
        if tag == "equal":
            continue
        for line in lines(base)[i1:i2] + lines(stem)[j1:j2]:
            if not ALLOWED.match(line):
                fails.append(f"{stem}.ppd differs from {base}.ppd in {line!r}")
    return fails


def check_unread_keywords():
    """`*VariablePaperSize` is read by no code of CUPS 2.4.20's libcups, DYMO's driver or the port; CUPS reads
    `*RequiresPageRegion` only in `ppd_handle_media` (ppd-emit.c), where it decides nothing for a PPD with no
    `ManualFeed` and no `InputSlot` (:1177-1179 `(!manual_feed && !input_slot)` takes the PageSize code first)."""
    fails = []
    trees = [CUPS, os.path.join(ROOT, "reference", "dymo-cups-drivers-1.4.0", "src"),
             os.path.join(ROOT, "crates", "engine", "src", "ports", "dymo_cups"), os.path.join(HERE, "dymo-labelwriter-450-check.py")]
    hits = {"VariablePaperSize": [], "RequiresPageRegion": []}
    for t in trees:
        files = [t] if os.path.isfile(t) else [os.path.join(d, f) for d, _, fs in os.walk(t) for f in fs
                                                if f.endswith((".c", ".h", ".cpp", ".rs", ".py"))]
        for f in files:
            text = open(f, encoding="latin-1").read()
            if f.endswith(".rs"):  # Rust comments name keywords without reading them
                text = "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))
            for k in hits:
                if k in text:
                    hits[k].append(os.path.relpath(f, ROOT))
    if hits["VariablePaperSize"]:
        fails.append(f"VariablePaperSize is read in {hits['VariablePaperSize']}")
    if hits["RequiresPageRegion"] != ["reference/cups-2.4.20/cups/ppd-emit.c"]:
        fails.append(f"RequiresPageRegion is in {hits['RequiresPageRegion']}")
    emit = open(os.path.join(CUPS, "ppd-emit.c"), encoding="latin-1").read()
    body = emit[emit.index("\nppd_handle_media(ppd_file_t *ppd)\t"):]
    body = body[:body.index("\n}\n")]
    if "(!manual_feed && !input_slot) ||" not in body or body.index("(!manual_feed && !input_slot)") > body.index("Use PageRegion code"):
        fails.append("ppd_handle_media does not take the PageSize code first when there is no ManualFeed and no InputSlot")
    for stem, _, _, _ in MODELS:
        if any(re.match(r"\*(OpenUI \*)?(ManualFeed|InputSlot)\b", l) for l in lines(stem)):
            fails.append(f"{stem}.ppd has a ManualFeed or InputSlot option")
    return fails


def check_class(lw, stem, cls):
    """The class raster2dymolw.cpp takes for the PPD's `*ModelName`, and its width (84 bytes, no entry of its own)."""
    def src(p):
        return open(os.path.join(lw.REF, p), encoding="latin-1").read()
    fails = []
    main = src("src/lw/raster2dymolw.cpp")
    lwf = src("src/lw/CupsFilterLabelWriter.cpp")
    name = lw.parse_ppd()[0][0]
    m = re.search(r'else if \((!strcasecmp\(ppd->modelname, "[^"]+"\)\s*(\|\|\s*)?)+\)\s*\{\s*if \(IsBackchannelSupported\(\)\)\s*\{\s*CCupsFilter<CLabelWriterDriver400, CDriverInitializerLabelWriterWithLM, CLabelWriterLanguageMonitor> Filter;', main)
    in_400 = bool(m) and f'"{name}"' in m.group(0)
    if cls == "400" and not in_400:
        fails.append(f"{stem}: {name!r} is not in the CLabelWriterDriver400 list")
    if cls == "base":
        if name in re.findall(r'strcasecmp\(ppd->modelname, "([^"]+)"\)', main):
            fails.append(f"{stem}: {name!r} is in a list of raster2dymolw.cpp")
        last_else = main[[x.start() for x in re.finditer(r"\n    else\n    \{\n      if \(IsBackchannelSupported\(\)\)", main)][-1]:]
        if "CCupsFilter<CLabelWriterDriver, CDriverInitializerLabelWriterWithLM, CLabelWriterLanguageMonitor> Filter;" not in last_else:
            fails.append("the last else of raster2dymolw.cpp does not take CLabelWriterDriver with the monitor")
    if "MaxPrintWidth_(84)" not in src("src/lw/LabelWriterDriver.cpp"):
        fails.append("MaxPrintWidth_(84) not in LabelWriterDriver.cpp")
    if f'"{name}"' in lwf:
        fails.append(f"{stem}: {name!r} has an entry of its own in CupsFilterLabelWriter.cpp")
    return fails


def printer_groups():
    """Papers.xml's PrinterGroups (comments taken out): each driver name, its paper group and its excluded papers."""
    papers = open(os.path.join(ROOT, "reference", "dymo-connect-1.6.4.18", "catalog", "Papers.xml"),
                  encoding="utf-8-sig", errors="replace").read()
    papers = re.sub(r"<!--.*?-->", "", papers, flags=re.S)
    out = {}
    for m in re.finditer(r'<PrinterGroup PaperGroupId="([^"]+)">(.*?)</PrinterGroup>', papers, re.S):
        excluded = re.findall(r"<PaperName>([^<]+)</PaperName>", m.group(2))
        for name in re.findall(r"<DriverName>([^<]+)</DriverName>", m.group(2)):
            out[name] = (m.group(1), excluded)
    return out


def check_catalogue(lw, stem, group_of):
    """Its PrinterGroup: none (the 330 Turbo), or the very group of the 400 or the 450, so it takes the same rolls
    (`geometry::lw400::rolls` less `dymo_connect_lw400::EXCLUDED_PAPERS`; the 450's unfiltered, as none of the 450
    group's excluded papers is a paper of `dymo_connect_lw450.rs`)."""
    fails = []
    groups = printer_groups()
    name = lw.parse_ppd()[0][0]
    if group_of is None:
        if name in groups:
            fails.append(f"{stem}: {name!r} is in a PrinterGroup")
        return fails
    if groups.get(name) != groups.get(group_of):
        fails.append(f"{stem}: {name!r} is not in the PrinterGroup of {group_of!r}")
    if group_of == "DYMO LabelWriter 400":
        gen = open(os.path.join(ROOT, "crates", "engine", "src", "ports", "dymo_connect_lw400.rs")).read()
        if re.findall(r'^    "(.*)",$', gen, re.M) != groups[name][1]:
            fails.append(f"{stem}: its excluded papers are not dymo_connect_lw400.rs's")
    if group_of == "DYMO LabelWriter 450":
        rolls = open(os.path.join(ROOT, "crates", "engine", "src", "ports", "dymo_connect_lw450.rs")).read()
        papers = set(re.findall(r'paper: "([^"]+)"', rolls))
        both = papers & set(groups[name][1])
        if both:
            fails.append(f"{stem}: excluded papers among the 450's rolls: {sorted(both)}")
    return fails


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "check"
    ok = True
    for stem, base, cls, group_of in MODELS:
        lw = lw_for(stem)
        if cmd == "proof":
            print(f"== {stem}.ppd ({lw.DESC})")
            if lw.proof() != 0:
                ok = False
            continue
        text = lw.generate()
        if cmd == "gen":
            open(lw.OUT, "w").write(text)
            print("wrote", lw.OUT)
            continue
        if (open(lw.OUT).read() if os.path.exists(lw.OUT) else "") != text:
            print(f"FAIL: ppd_{stem}.rs differs from what {stem}.ppd gives (run gen)")
            ok = False
        else:
            print(f"ok: ppd_{stem}.rs is what {stem}.ppd gives")
        fails = check_against_base(stem, base) + check_class(lw, stem, cls) + check_catalogue(lw, stem, group_of)
        for f in fails:
            print("FAIL:", f)
            ok = False
        if not fails:
            print(f"ok: {stem}.ppd is {base}.ppd but for its names; {lw.DESC} takes the {cls} class, width 84, "
                  + (f"the PrinterGroup of {group_of}" if group_of else "no PrinterGroup"))
    if cmd == "check":
        fails = check_unread_keywords()
        for f in fails:
            print("FAIL:", f)
            ok = False
        if not fails:
            print("ok: *VariablePaperSize is read nowhere; *RequiresPageRegion decides nothing without ManualFeed/InputSlot")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
