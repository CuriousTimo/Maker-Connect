# Ortur 10 W laser (LU2-10A): power and speed per material and thickness

Research for the Ortur Laser Master 2 Pro S2 with the 10 W module (`profiles/ortur/lm2-pro-s2.toml`).
LaserFoundry, the laser stack's reference, has no material settings, so these are Ortur's own.

## Source

Ortur, [Materials Reference](https://ortur.net/pages/materials-reference), read 2026-11-28, column
**LU2-10A** (10 W). Legend, as the page gives it: M3 = cutting mode, M4 = engraving mode, S = power
(S1000 = 100 %), L/mm = lines per mm, × = not recommended. Ortur's notes, verbatim:
- "The results would be different in even the same material with different finishing or different
  colors. So you need to adjust the speed and power rate based on different objects. Also, please
  adjust the focal length to be the best, and make the focal spot to be the smallest."
- "It couldn't engrave or cut directly: Glossy metal plate, Transparent materials, Reflecting
  materials, Some materials in white color or pervious to light, etc."
- "When the laser engraver is working, the operator must pay close attention and not place it alone
  to prevent the-engraved material from catching fire."

Read through a fetch tool that summarised the page into tables; **not checked line by line against
the page**. Check a row before relying on it.

## Cutting (M3, S1000 = 100 %)

| Material | Thickness | Speed mm/min | Passes |
|---|---|---|---|
| MDF | 3 mm | 250 | 2 |
| MDF | 5 mm | 250 | 3 |
| Plywood | 1.6 mm | 500 | 1 |
| Plywood | 2.8 mm | 300 | 1 |
| Plywood | 5 mm | 350 | 3 |
| Plywood | 8 mm | 200 | 3 |
| Plywood | 10 mm | 100 | 5 |
| Pine | 3 mm | 300 | 1 |
| Pine | 5 mm | 250 | 1 |
| Pine | 8 mm | 100 | 1 |
| Pine | 10 mm | 100 | 2 |
| Pine | 12 mm | 100 | 3 |
| Pine | 15 mm | 100 | 5 |
| Pine | 19 mm | 100 | 8 |
| Paulownia | 3 mm | 800 | 1 |
| Paulownia | 5 mm | 300 | 1 |
| Paulownia | 8 mm | 200 | 1 |
| Paulownia | 10 mm | 200 | 4 |
| Paulownia | 12 mm | 200 | 5 |
| Paulownia | 15 mm | 200 | 6 |
| Grey cardboard | 3 mm | 300 | 1 |
| Grey cardboard | 6 mm | 200 | 5 |
| White cardboard | 2 mm | 200 | 1 |
| White cardboard | 3 mm | 300 | 3 |
| Corrugated cardboard | 3 mm | 700 | 1 |
| Corrugated cardboard | 6 mm | 250 | 1 |
| Black acrylic | 5 mm | 100 | 3 |
| Black acrylic | 8 mm | 70 | 6 |
| PVC | 3 mm | 1000 | 1 |
| PVC | 5 mm | 700 | 1 |
| PVC | 7 mm | 200 | 1 |
| Leather | 2 mm | 300 | 1 |
| A4 paper | — | 4500 | 1 |
| Knit | — | 1000 | 1 |
| Cotton | 0.3 mm | 1000 | 1 |
| PE plastic | 0.3 mm | 1000 | 1 |
| Bamboo | 8 mm | 200 | 10 |
| Silica gel | 3 mm | 200 | 8 |

Plywood 15 mm and black acrylic 15 mm and thicker: × for the 10 W module.

**Differs within the source:** Ortur's LightBurn cutting table gives other values for three rows than
its LaserGRBL table above: plywood 5 mm 300 mm/min 1 pass; plywood 8 mm 100 mm/min 1 pass; plywood
10 mm 100 mm/min 8 passes. Which is right is not checked.

## Engraving, line mode (M4)

| Material | Speed mm/min | Power S (of 1000) | Lines/mm |
|---|---|---|---|
| MDF | 20000 | 1000 | 10 |
| Plywood | 15000 | 1000 | 10 |
| Pine | 20000 | 1000 | 15 |
| Paulownia | 20000 | 700 | 10 |
| Paperboard | 20000 | 700 | 10 |
| A4 paper (not white) | 3000 | 150 | 10 |
| Kraft paper 250 g | 20000 | 600 | 10 |
| Leather | 20000 | 600 | 10 |
| Black acrylic | 20000 | 1000 | 10 |
| Bamboo | 15000 | 1000 | 10 |
| Cobblestone | 1000 | 1000 | 10 |
| Ceramics | 5000 | 1000 | 20 |
| Ceramic tile | 8000 | 1000 | 10 |
| Glass | 5000 | 1000 | 15 |
| Coated metal | 10000 | 250 | 10 |
| Plated metal | 200 | 1000 | 10 |
| Stainless steel | 2000 | 1000 | 10 |
| ABS | 20000 | 1000 | 10 |
| Rubber | 10000 | 1000 | 10 |
| Silica gel | 2000 | 1000 | 10 |
| Knit | 20000 | 1000 | 15 |
| Cotton | 20000 | 1000 | 15 |

The Ortur LM2 Pro S2's own maximum speed is not in this page or in our profile; 20000 mm/min may be
above what the machine reaches. Not checked.

## Open

- Check each row against the page itself (the fetch summarised it).
- The machine's maximum speed (`$110`/`$111`) from its own settings.
