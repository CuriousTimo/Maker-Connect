# profiles/brother/*.toml from brother_ql's ALL_LABELS (0dee94b) and glabels-qt cee96c8. Run from the repo root
# with reference/.venv-brother-ql/bin/python; the profiles test checks the result against the port.
from brother_ql.labels import ALL_LABELS, FormFactor, Color
# glabels-qt cee96c8 templates/brother-other-templates.xml: part -> (line, roll mm across, length mm or None)
DK = {"12":("DK-22214",196),"29":("DK-22210",183),"38":("DK-22225",218),"50":("DK-22223",207),
      "54":("DK-N44224",240),"62":("DK-22205",165),"103":("DK-22246",229),
      "17x54":("DK-11204",63),"17x87":("DK-11203",52),"23x23":("DK-11221",128),"29x90":("DK-11201",26),
      "39x90":("DK-11208",86),"62x29":("DK-11209",98),"62x100":("DK-11202",39),"102x51":("DK-11240",138),
      "103x164":("DK-11247",149),"d12":("DK-11219",118),"d24":("DK-11218",108),"d58":("DK-11207",75)}
# sudomesh/ql570 gives other numbers for these (journal:brother-ql:0005): "not checked".
CONFLICT = {"50", "54"}
# The owner's own roll's box (2026-12-03, "ja, noem hem DK-N55224").
OWNER = {"54": ("DK-N55224", "the owner's own roll's box (2026-12-03, \"ja, noem hem DK-N55224\"); glabels-qt line 240 says DK-N44224")}
for model, slug in (("QL-580N","ql-580n"),("QL-1060N","ql-1060n")):
    out = f'''brand = "Brother"
model = "{model}"
kind = "label"
firmware = "brother-ql"   # brother_ql 0dee94b's raster protocol, over USB or TCP 9100 (#307)
dpi = 300

[detect]
machine_type = "Brother {model}"
printer_type = "brother.{slug}"   # its type over the Prusa Connect protocol (prusa-sdk-extension.md part 1)

# The labels: brother_ql's (`labels.py:83-111`, its order, those that work with the {model}), each
# as `page_size`, its name brother_ql's `Label.name`. The number on the box: glabels-qt's
# (j-evins/glabels-qt, GPL-3.0, cee96c893a629e708e006e9b66410bf4fcb50fb2,
# templates/brother-other-templates.xml, the line given; owner 2026-12-03 "ja, glabels-qt als bron").
# None there, or another number in sudomesh/ql570: "DK number not checked". Not offered: P-touch
# tape (pt24) and black/red tape (62red: red printing is not ported). The printer cannot tell which
# roll is in: the owner chooses.
'''
    for l in ALL_LABELS:
        if not l.works_with_model(model) or l.form_factor == FormFactor.PTOUCH_ENDLESS or l.color == Color.BLACK_RED_WHITE:
            continue
        w, h = l.tape_size
        dk = DK.get(l.identifier)
        if l.identifier in OWNER:
            (id_, note), name = OWNER[l.identifier], l.name
        elif dk and l.identifier not in CONFLICT:
            id_, note = dk[0], f"glabels-qt line {dk[1]}"
            name = l.name
        elif dk:
            id_, note = l.identifier, f"glabels-qt line {dk[1]} says {dk[0]}; sudomesh/ql570 differs"
            name = f"{l.name} · DK number not checked"
        else:
            id_, note = l.identifier, "no DK number in glabels-qt"
            name = f"{l.name} · DK number not checked"
        out += f'\n[[media]]\nid = "{id_}"   # {note}\nname = "{name}"\npage_size = "{l.identifier}"\nwidth_mm = {w}\n'
        if h:
            out += f"length_mm = {h}\n"
    open(f"profiles/brother/{slug}.toml", "w").write(out)
    print(slug, out.count("[[media]]"))
