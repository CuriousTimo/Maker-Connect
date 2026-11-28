# Drill press (VFD over Modbus): RPM per material and drill diameter

Research for a drill press with a VFD on Modbus. **Not checked against a drill maker's table**: the
cutting speeds below are one secondary source, and no maker's own data (Dormer, Gühring) could be
read on 2026-11-28 (their tables are in PDFs that were not fetched). Treat these as a starting point,
not as values the hub may send to a machine.

## Source

Wikipedia, [Speeds and feeds](https://en.wikipedia.org/wiki/Speeds_and_feeds), table "Cutting speeds
for various materials using a plain high-speed steel cutter", which it cites mostly to Brown & Sharpe
(and smithy.com for aluminium). Its conditions, verbatim: "a tool life of 1 hour, dry cutting (no
coolant), and at medium feeds".

Formula, from the same page: `RPM = 1000 × Speed / (π × Diameter)` (speed in m/min, diameter in mm).

**Known problems in the source** (why "not checked"):
- The table is for a cutter in general, not for twist drills.
- Some rows contradict themselves between m/min and ft/min: "Mild Steel 3–38 MPM / 10–125 SFM";
  "Leaded Steel 91 MPM / 30 SFM"; "Carbon Steels 4–51 MPM / 0–70 SFM". The m/min column is used here.
- Cast iron is given as "1–2 MPM / 6–8 SFM", far below usual practice, so it is left out.

## RPM per drill diameter (HSS, from the m/min column)

| Material | vc m/min | Ø3 | Ø5 | Ø6 | Ø8 | Ø10 | Ø13 |
|---|---|---|---|---|---|---|---|
| Aluminium | 122–305 | 12940–32360 | 7770–19420 | 6470–16180 | 4850–12140 | 3880–9710 | 2990–7470 |
| Brass | 90–210 | 9550–22280 | 5730–13370 | 4770–11140 | 3580–8360 | 2860–6680 | 2200–5140 |
| Bronze | 24–45 | 2550–4770 | 1530–2860 | 1270–2390 | 950–1790 | 760–1430 | 590–1100 |
| Free-cutting steel | 35–69 | 3710–7320 | 2230–4390 | 1860–3660 | 1390–2750 | 1110–2200 | 860–1690 |
| Mild steel | 3–38 | 320–4030 | 190–2420 | 160–2020 | 120–1510 | 100–1210 | 70–930 |
| Stainless steel (300/400) | 23–40 | 2440–4240 | 1460–2550 | 1220–2120 | 920–1590 | 730–1270 | 560–980 |
| Acrylic (with coolant) | 15 | 1590 | 950 | 800 | 600 | 480 | 370 |
| Acetal (Delrin) | 11 | 1170 | 700 | 580 | 440 | 350 | 270 |
| Wood | 183–305 | 19420–32360 | 11650–19420 | 9710–16180 | 7280–12140 | 5830–9710 | 4480–7470 |

RPM rounded to 10. A drill press's spindle range caps the top of most rows; the table does not.

## Open

- A drill maker's own table (Dormer, Gühring HSS jobber series PDFs) to replace this one.
- Cast iron and plastics other than acrylic and acetal.
