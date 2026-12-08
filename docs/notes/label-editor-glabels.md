# The label editor: a proposal after glabels-qt (#6, #308)

Status: **proposal for the owner** (2026-12-08). Nothing is built.

The owner, 2026-12-08: "#6 heeft overlap met #308. Het is meer dat we ook moeten uitbreiden in label
design dan het minimale wat je nu hebben? voorstel op goed voorbeeld?", and on the example: "zoek
uit... glabels-qt is een goed voorbeeld".

glabels-qt is the **example for our UI**, not a reference for anything sent to a printer. What goes to
a label printer stays exactly as today: the PNG that each printer's own reference driver sends
(labelle for the LabelManager, DYMO's CUPS driver for the LabelWriter). Everything below is our own UI,
which CLAUDE.md §2 allows.

## What we have today

Two separate editors on each label printer's page, `label.js` (LabelManager PnP) and
`labelwriter.js` (LabelWriter):

- **LabelManager PnP:** one text block with a choice of 4 fonts, size, weight and alignment; frame;
  invert; orientation; one QR or barcode; one drawing (image); a preview in printer dots.
- **LabelWriter:** text, one code, copies, the roll, shift and turn.

Everything sits in a fixed layout. #6 moves the editor to Prepare as one editor ("Never two
editors"). #308 asks for more fonts and icons on the buttons.

## What glabels-qt does

Source: `reference/glabels-qt` (j-evins/glabels-qt `203c72a`, GPL-3.0), read by a ref-scout pass.
Paths are relative to that tree.

| Area | glabels-qt |
|---|---|
| Objects | Text, Box, Line, Ellipse, Image, Barcode (`glabels/MainWindow.cpp:460-485`). QR is a barcode style, not an object of its own |
| Every object | position, size, lock aspect, transform (rotation), shadow (`model/ModelObject.hpp:117-187`) |
| Text | family, size, bold, italic, underline, colour, horizontal and vertical alignment, wrap (word / anywhere / none), line spacing, auto-shrink (`model/ModelTextObject.hpp:89-167`) |
| Box, ellipse, line | line width, line colour, fill colour (`ModelShapeObject.hpp:71-95`) |
| Barcode | data, show text, checksum, per style (`ModelBarcodeObject.hpp:80-116`). Built in: code39, UPC-A, EAN-13, DataMatrix and more; QR through qrencode at error level M (`backends/barcode/QrEncode.cpp:59`); about 80 more through zint |
| Editing | click, Ctrl-click and rubber-band select; drag; arrow keys; resize handles; rotate 90° and flip; align left, centre, right, top, bottom; centre on the label; to front and to back; grid; undo and redo; copy and paste; zoom (`glabels/LabelEditor.cpp`, `model/Model.hpp:144-214`) |
| Merge | CSV, TSV, colon and semicolon files, with or without a header line (`backends/merge/Factory.cpp:51-92`); fields as `${NAME}` in text and barcode data, with a format, a default and a newline modifier (`docs/SUBSTITUTION-FIELD-SPEC.md`); one tick per record |
| Counters | variables of type text, integer, decimal or colour, stepped per label, per copy or per page (`model/Variable.hpp:37-50`) |
| Templates | 1797 label formats from 54 vendors, among them **continuous tape** with a minimum, maximum and default length (`templates/glabels-4.0.dtd:249-256`; only 7, all Brother DK); a wizard for one's own formats |
| Fonts | the system's fonts (`glabels/ui/ObjectEditor.ui:366`) |
| Output | print or PDF; `glabels-batch` from the command line. No image export |

## The proposal

Each step is usable on its own, in this order.

1. **One editor in Prepare (#6).** `/prepare/label`, with a printer picker preset when coming from a
   printer. The label's size comes from the tape or roll loaded in that printer; tape is continuous,
   so its length follows the content or is set, as glabels' continuous labels. The printer pages keep
   what is about the printer and link to the editor.
2. **Objects instead of one fixed layout.** Text, QR and barcode, image, line, box and ellipse, each
   with its own position and size. They are selected, dragged, resized with handles, moved with the
   arrow keys, aligned, and put to the front or back; with undo and redo, as glabels.
3. **Text as glabels has it.** Font, size, bold, italic, underline, alignment, wrap and
   auto-shrink. **Fonts served by the hub (#308)**, so a label looks the same in every browser.
   **Icons on the buttons (#308).**
4. **Labels from a list (merge).** `${field}` in text and codes, filled from a CSV, or from the hub's
   own lists: spools, materials, locations, members. One label per row, with ticks to choose the rows.
   A counter for serial numbers.
5. **Saved designs per space.** A design is kept and reused, and a printer's page can print one
   directly.

## What not to take from glabels

- **Sheets of labels and PDF output:** our printers print one label at a time from tape or a roll.
- **The 1797 sheet formats:** our formats are the tapes and rolls the printers' profiles already know
  (`profiles/*/…toml` `media`).
- **Shadows and colour fills:** our printers print one colour.
- **About 80 zint barcode styles:** the codes our editors make today are enough unless the owner names
  more.

## For the owner to choose

- Which steps, and in which order.
- In step 4, which of the hub's lists come first.
- Whether a design belongs to one person or to the whole space.

## Not checked

- How `glabels-qt` lays text out on continuous tape beyond its length spinbox.
- labelle's GUI (`labelle-gui`), the other possible example for tape: not fetched.
- Whether the Brother QL has an editor of its own in the hub today.
