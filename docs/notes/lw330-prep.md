# LW330 Reference Facts (from reference/dymo-connect-1.6.4.18 and reference/dymo-cups-drivers-1.4.0)

Reference tree: reference/dymo-connect-1.6.4.18 @ (extracted from DCDMac1.6.4.18-Arm64.pkg, SOURCE.txt:1-7) + reference/dymo-cups-drivers-1.4.0 @ c60797e7e986ca329f46e9a6ab1cb6382383952b15685ed69fd91f3c7ed64f71

---

## 1. PPD: lw330.ppd (LabelWriter 330)

### Model identification
- `*ModelName: "DYMO LabelWriter 330"` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:42
- `*Product: "(DYMO LabelWriter 330)"` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:28
- `*PCFileName: "LW330.PPD"` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:26
- `*NickName: "DYMO LabelWriter 330"` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:43
- `*ShortNickName: "DYMO LabelWriter 330"` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:44

### Resolution
- `*DefaultResolution: 300dpi` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:445
- Only one Resolution choice: `*Resolution 300dpi/300 DPI: "<</HWResolution[300 300]>>setpagedevice"` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:446
- No 203dpi or 203x138dpi choices (CupsFilterLabelWriter.cpp only matches those two; 300dpi means SetResolution not called)

### PageSize choices (57 entries, *PageSize + *PageRegion identical)
| Key | Label | PageSize [w h] | Source |
|-----|-------|----------------|--------|
| w154h64 | 11351 Jewelry Label | [154 64] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:150 |
| w72h154 | 11352 Return Address Int | [72 154] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:151 |
| w72h72 | 11353 Multi-Purpose | [72 72] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:152 |
| w162h90 | 11354 Multi-Purpose | [162 90] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:153 |
| w54h144 | 11355 Multi-Purpose | [54 144] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:154 |
| w118h252 | 11356 White Name badge | [118 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:155 |
| w167h188 | 14681 CD/DVD Label | [167 188] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:156 |
| w79h252 | 30252 Address | [79 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:157 |
| w167h252 | 30253 Address (2 up) | [167 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:158 |
| w167h288 | 30256 Shipping | [167 288] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:159 |
| w154h198 | 30258 Diskette | [154 198] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:160 |
| w82h248 | 30277 File Folder (2 up) | [82 248] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:161 |
| w154h64.1 | 30299 Jewelry Label (2 up) | [154 64] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:162 |
| w79h252.1 | 30320 Address | [79 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:163 |
| w102h252 | 30321 Large Address | [102 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:164 |
| w154h286 | 30323 Shipping | [154 286] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:165 |
| w154h198.1 | 30324 Diskette | [154 198] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:166 |
| w54h424 | 30325 Video Spine | [54 424] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:167 |
| w131h221 | 30326 Video Top | [131 221] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:168 |
| w57h248 | 30327 File Folder | [57 248] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:169 |
| w54h144.1 | 30330 Return Address | [54 144] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:170 |
| w72h72.1 | 30332 1 in x 1 in | [72 72] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:171 |
| w72h72.2 | 30333 1/2 in x 1 in (2 up) | [72 72] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:172 |
| w162h90.1 | 30334 2-1/4 in x 1-1/4 in | [162 90] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:173 |
| w73h86 | 30335 1/2 in x 1/2 in (4 up) | [73 86] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:174 |
| w72h154.1 | 30336 1 in x 2-1/8 in | [72 154] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:175 |
| w118h252.1 | 30337 Audio Cassette | [118 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:176 |
| w54h203 | 30339 8mm Video (2 up) | [54 203] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:177 |
| w54h180 | 30345 3/4 in x 2-1/2 in | [54 180] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:178 |
| w36h136 | 30346 1/2 in x 1-7/8 in | [36 136] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:179 |
| w72h108 | 30347 1 in x 1-1/2 in | [72 108] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:180 |
| w65h90 | 30348 9/10 in x 1-1/4 in | [65 90] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:181 |
| w167h288.1 | 30364 Name Badge Label | [167 288] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:182 |
| w168h252 | 30365 Name Badge Card | [168 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:183 |
| w144h169 | 30370 Zip Disk | [144 169] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:184 |
| w71h144 | 30373 Price Tag Label | [71 144] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:185 |
| w144h252 | 30374 Appointment Card | [144 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:186 |
| w80h144 | 30376 Hanging File Insert | [80 144] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:187 |
| w162h504 | 30383 PC Postage 3-Part | [162 504] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:188 |
| w167h540 | 30384 PC Postage 2-Part | [167 540] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:189 |
| w167h756 | 30387 PC Postage EPS | [167 756] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:190 |
| w167h188.1 | 30854 CD Label | [167 188] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:191 |
| w176h292 | 30856 Badge Card Label | [176 292] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:192 |
| w167h288.2 | 30857 Badge Label | [167 288] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:193 |
| w112h126 | 30886 CD Label | [112 126] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:194 |
| w79h252.2 | 99010 Standard Address | [79 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:195 |
| w102h252.1 | 99012 Large Address | [102 252] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:196 |
| w154h286.1 | 99014 Name Badge Label | [154 286] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:197 |
| w154h286.2 | 99014 Shipping | [154 286] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:198 |
| w154h198.2 | 99015 Diskette | [154 198] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:199 |
| w63h419 | 99016 Video Spine | [63 419] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:200 |
| w139h221 | 99016 Video Top | [139 221] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:201 |
| w36h144 | 99017 Suspension File | [36 144] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:202 |
| w108h539 | 99018 Small Lever Arch | [108 539] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:203 |
| w167h539 | 99019 Large Lever Arch | [167 539] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:204 |
| w154h7680 | Banner | [154 7680] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:205 |
| w154h792 | Continuous, Wide | [154 792] | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:206 |

- `*DefaultPageSize: w167h288` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:149
- `*DefaultImageableArea: w167h288` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:271
- `*DefaultPaperDimension: w167h288` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:330

### CustomPageSize
- `*ParamCustomPageSize Width: 1 points 10 161.28` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:393
- `*ParamCustomPageSize Height: 2 points 10 7680` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:394
- `*ParamCustomPageSize WidthOffset/Width Offset: 3 points 0 0` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:395
- `*ParamCustomPageSize HeightOffset/Height Offset: 4 points 0 0` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:396
- `*ParamCustomPageSize Orientation: 5 int 0 0` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:397

### Print Quality / Density / Halftoning
- `*DefaultDymoHalftoning: ErrorDiffusion` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:451
- `*DefaultDymoPrintDensity: Normal` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:505
- `*DefaultDymoPrintQuality: Text` — reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:569
- Resolution only 300dpi (matches LW320, differs from LW450 which has 300x600dpi)

---

## 2. PPD: lw330t.ppd (LabelWriter 330 Turbo)

### Model identification
- `*ModelName: "DYMO LabelWriter 330 Turbo"` — reference/dymo-connect-1.6.4.18/ppd/lw330t.ppd:43
- `*Product: "(DYMO LabelWriter 330 Turbo)"` — reference/dymo-connect-1.6.4.18/ppd/lw330t.ppd:28
- `*PCFileName: "LW330T.PPD"` — reference/dymo-connect-1.6.4.18/ppd/lw330t.ppd:26
- `*NickName: "DYMO LabelWriter 330 Turbo"` — reference/dymo-connect-1.6.4.18/ppd/lw330t.ppd:44
- `*ShortNickName: "DYMO LabelWriter 330 Turbo"` — reference/dymo-connect-1.6.4.18/ppd/lw330t.ppd:45

### PageSize / Resolution / CustomPageSize
- Identical to lw330.ppd (all 57 PageSize entries same, resolution 300dpi only, same custom range)
- `*VariablePaperSize: False` — reference/dymo-connect-1.6.4.18/ppd/lw330t.ppd:40 (extra line not in lw330.ppd)

---

## 3. Driver class selection: raster2dymolw.cpp:78-123 (reference/dymo-cups-drivers-1.4.0)

### Twin Turbo list (lines 78-79)
```
!strcasecmp(ppd->modelname, "DYMO LabelWriter Twin Turbo")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter 450 Twin Turbo")
```
— reference/dymo-cups-drivers-1.4.0/src/lw/raster2dymolw.cpp:78-79
→ LW330 ("DYMO LabelWriter 330") and LW330 Turbo ("DYMO LabelWriter 330 Turbo") are **NOT** in this list.

### 400/450 list (lines 92-98)
```
!strcasecmp(ppd->modelname, "DYMO LabelWriter 400")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter 400 Turbo")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter DUO Label")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter 4XL")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter 450")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter 450 Turbo")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter 450 DUO Label")
```
— reference/dymo-cups-drivers-1.4.0/src/lw/raster2dymolw.cpp:92-98
→ LW330 and LW330 Turbo are **NOT** in this list.

### Else branch (lines 111-123)
Both fall to the final `else` which uses:
```
CCupsFilter<CLabelWriterDriver, CDriverInitializerLabelWriterWithLM, CLabelWriterLanguageMonitor>
```
— reference/dymo-cups-drivers-1.4.0/src/lw/raster2dymolw.cpp:111-123
→ **Base class `CLabelWriterDriver`** (same as LW320, LW300, LW310, LW315, SE450).

---

## 4. Print width (MaxPrintWidth in bytes)

### Default
- `MaxPrintWidth_(84)` bytes (672 dots) — reference/dymo-cups-drivers-1.4.0/src/lw/LabelWriterDriver.cpp:38

### Model-specific overrides (CupsFilterLabelWriter.cpp:66-75)
```cpp
if (!strcasecmp(ppd->modelname, "DYMO LabelWriter 300")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter 310")
|| !strcasecmp(ppd->modelname, "DYMO LabelWriter 315"))
    Driver.SetMaxPrintWidth(58);

if (!strcasecmp(ppd->modelname, "DYMO LabelWriter 4XL"))
    Driver.SetMaxPrintWidth(156);

if (!strcasecmp(ppd->modelname, "DYMO LabelWriter SE450"))
    Driver.SetMaxPrintWidth(56);
```
— reference/dymo-cups-drivers-1.4.0/src/lw/CupsFilterLabelWriter.cpp:66-75
→ **LW330 and LW330 Turbo are NOT listed** → use default **84 bytes (672 dots)**.

---

## 5. Papers.xml catalogue (reference/dymo-connect-1.6.4.18/catalog/Papers.xml)

### PrinterGroups search for LW330
- PrinterGroup LabelWriter400 (lines 1099-1121): DriverNames = 400, 400 Turbo, Twin Turbo, DUO Label → **NOT LW330**
- PrinterGroup LabelWriter400 (lines 1122-1141): commented-out 450 variants → **NOT LW330**
- PrinterGroup LabelWriter400 (lines 1142-1167): Wireless, 450, 450 Turbo, 450 Twin Turbo, 450 DUO, 450s, 450v → **NOT LW330**
- PrinterGroup LabelWriter400 (lines 1169-1195): 550 series → **NOT LW330**
- PrinterGroup LabelWriter400 (lines 1196-1202): 4XL → **NOT LW330**
- PrinterGroup LabelWriter400 (lines 1204-1215): 5XL → **NOT LW330**
- PrinterGroup LabelWriterSE450 (lines 1216-1221): SE450 → **NOT LW330**
- Other groups: LM 640, DUO Tape, LM 420P, LM PNP, LM 280, MobileLabeler → **NOT LW330**

→ **LW330 and LW330 Turbo are in NO PrinterGroup** (same as LW320).

### Consequence (per labelwriter-models.md rule)
> **In no group (the 320): one roll per `PageSize` choice (`lw320::rolls`).**

→ LW330 gets one roll per PageSize choice (57 rolls), no ExcludedPapers to filter.

---

## 6. Differences from LW400

| Aspect | LW400 | LW330 |
|--------|-------|-------|
| ModelName | "DYMO LabelWriter 400" | "DYMO LabelWriter 330" |
| Driver class | CLabelWriterDriver400 | CLabelWriterDriver (base) |
| PrinterGroup in Papers.xml | Yes (LabelWriter400 group) | **No** |
| Rolls source | Catalogue (with 13 exclusions) | One per PageSize (57) |
| Resolution choices | Only 300dpi | Only 300dpi |
| MaxPrintWidth | 84 bytes (default) | 84 bytes (default) |
| PageSize count | 61 (has extra aliases) | 57 |

---

## 7. Differences from LW320

| Aspect | LW320 | LW330 |
|--------|-------|-------|
| ModelName | "DYMO LabelWriter 320" | "DYMO LabelWriter 330" |
| Product | "(DYMO LabelWriter 320)" | "(DYMO LabelWriter 330)" |
| PCFileName | "LW320.PPD" | "LW330.PPD" |
| Driver class | CLabelWriterDriver (base) | CLabelWriterDriver (base) |
| PrinterGroup in Papers.xml | No | No |
| Rolls source | One per PageSize (57) | One per PageSize (57) |
| Resolution | Only 300dpi | Only 300dpi |
| MaxPrintWidth | 84 bytes | 84 bytes |
| PageSize count | 57 | 57 |
| PageSize entries | Identical values | Identical values |

---

## 8. Device URI (for agent)
- LW330: `usb://DYMO/LabelWriter%20330` (from ModelName, as per 320/450 pattern)
- LW330 Turbo: `usb://DYMO/LabelWriter%20330%20Turbo`

**Not checked on unit**: what a real LW330 reports as MFG/MDL via IEEE-1284.

---

## 9. Not found in reference

| Fact | Status |
|------|--------|
| USB product ID (for agent Kind match) | not found |
| IEEE-1284 device ID string from real printer | not found |
| Status byte format from real printer | not found |
| USB interface/endpoints | not found |
| Label position accuracy on real hardware | not found |
| LW330-specific behaviour in raster2dymolw.cpp beyond class selection | not found |
| Any LW330-specific code in CupsFilterLabelWriter.cpp | not found |

---

## 10. Summary of facts for porting

| # | Fact | Value | Source |
|---|------|-------|--------|
| 1 | ModelName (LW330) | "DYMO LabelWriter 330" | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:42 |
| 2 | ModelName (LW330 Turbo) | "DYMO LabelWriter 330 Turbo" | reference/dymo-connect-1.6.4.18/ppd/lw330t.ppd:43 |
| 3 | Driver class | CLabelWriterDriver (base) | reference/dymo-cups-drivers-1.4.0/src/lw/raster2dymolw.cpp:111-123 |
| 4 | MaxPrintWidth | 84 bytes (672 dots) | reference/dymo-cups-drivers-1.4.0/src/lw/LabelWriterDriver.cpp:38, CupsFilterLabelWriter.cpp:66-75 |
| 5 | Resolution | 300dpi only | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:445-446 |
| 6 | PageSize count | 57 | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:150-206 |
| 7 | DefaultPageSize | w167h288 | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:149 |
| 8 | CustomPageSize Width range | 10–161.28 points | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:393 |
| 9 | CustomPageSize Height range | 10–7680 points | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:394 |
| 10 | PrinterGroup in Papers.xml | None | reference/dymo-connect-1.6.4.18/catalog/Papers.xml:1098-1259 |
| 11 | Rolls strategy | One per PageSize (57) | docs/design/labelwriter-models.md rule |
| 12 | DefaultHalftoning | ErrorDiffusion | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:451 |
| 13 | DefaultPrintDensity | Normal | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:505 |
| 14 | DefaultPrintQuality | Text | reference/dymo-connect-1.6.4.18/ppd/lw330.ppd:569 |

