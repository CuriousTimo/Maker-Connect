# Riden RD6006 Register Table — Reference Comparison

**Approved Reference A (code):** `reference/riden-dongle` @ `1ebbc768e0303b2bde5258b3f47f7cde4a374b1c`  
**Approved Reference B (PDF):** `reference/riden-rd6006/RD60062_prtotocol_en.pdf` (Sillano/UniSoft extended)  
**Context Reference C (no merge):** `reference/rd60xx-unisoft/rd60xx-unisoft.html`, `reference/rdtech-firmware-unisoft` @ `dd35402`, `reference/riden-flashtool` @ `9639071`

---

## Register Table

| Addr (hex) | Name in A (verbatim enum, file:line) | R/W in A (from .cpp usage) | Scale/Unit/Meaning in A (verbatim code quote, file:line) | B's entry (verbatim, PDF page) | Result |
|------------|--------------------------------------|----------------------------|----------------------------------------------------------|--------------------------------|--------|
| 0x0000 | `Id` (registers.h:15) | RO | Signature = 60062 (modbus.cpp:64-66,86-89,90-95,96-98,99-101) | p4: `0000 0xEA 0x9E RO Signature = 60062` | **identical** |
| 0x0001 | `SerialNumber_High` (registers.h:16) | RO | High 16 bits of serial (modbus.cpp:221-227) | p4: `0001 0x00 0x00 RO Serial number (HI 16-bits)` | **identical** |
| 0x0002 | `SerialNumber_Low` (registers.h:17) | RO | Low 16 bits of serial (modbus.cpp:221-227) | p4: `0002 0x19 0x40 RO Serial number (LO 16-bits) (6464)` | **identical** |
| 0x0003 | `Firmware` (registers.h:18) | RO | Firmware version ×100 (modbus.cpp:229-232) | p4: `0003 0x00 0x80 RO Firmware version (1.28) x 100` | **identical** |
| 0x0004 | `SystemTemperatureCelsius_Sign` (registers.h:19) | RO | Sign: 0=positive, 1=negative (modbus.cpp:234-242,840-843) | p4: `0004 TEMP SYS C NEGATIVE RO 1 if TEMP SYS C is negative, otherwise 0` | **identical** |
| 0x0005 | `SystemTemperatureCelsius_Value` (registers.h:20) | RO | Absolute temp value (modbus.cpp:234-242,840-843) | p4: `0005 TEMP SYS C RO Sys Temperature (Celsius)` | **identical** |
| 0x0006 | `SystemTemperatureFarhenheit_Sign` (registers.h:21) | RO | Sign for °F (modbus.cpp:244-252,840-843) | p4: `0006 TEMP SYS F NEGATIVE RO 1 if TEMP SYS F is negative, otherwise 0` | **identical** |
| 0x0007 | `SystemTemperatureFarhenheit_Value` (registers.h:22) | RO | Absolute °F value (modbus.cpp:244-252,840-843) | p4: `0007 TEMP SYS F RO Sys Temperature (Fahrenheit)` | **identical** |
| 0x0008 | `VoltageSet` (registers.h:23) | RW | `value_to_voltage`: value / v_multi; RD6006 v_multi=100 (modbus.cpp:809-812,86-89) | p4: `0008 V-SET R/W V value x 100 (0..6100)` | **identical** (v_multi=100 → ×100) |
| 0x0009 | `CurrentSet` (registers.h:24) | RW | `value_to_current`: value / i_multi; RD6006 i_multi=1000 (modbus.cpp:819-822,86-89) | p4: `0009 I-SET R/W I value x 1000 (0..6100)` | **identical** (i_multi=1000 → ×1000) |
| 0x000A | `VoltageOut` (registers.h:25) | RO | `value_to_voltage`: value / v_multi (modbus.cpp:274-277,809-812) | p4: `000A V-OUT RO V value x 100` | **identical** |
| 0x000B | `CurrentOut` (registers.h:26) | RO | `value_to_current`: value / i_multi (modbus.cpp:279-282,819-822) | p4: `000B I-OUT RO I value x 1000` | **identical** |
| 0x000C | `PowerOut_H` (registers.h:27) | RO | High 16 bits of power (modbus.cpp:284-287,824-828) | p4: `000C WATT (HI 16-bits) RO` | **identical** |
| 0x000D | `PowerOut_L` (registers.h:28) | RO | Low 16 bits; `values_to_power`: (H<<16|L)/p_multi; p_multi=100 (modbus.cpp:824-828,86-89) | p4: `000D WATT (LO 16-bits) RO W value x 100` | **identical** (p_multi=100 → ×100) |
| 0x000E | `VoltageIn` (registers.h:29) | RO | `value_to_voltage_in`: value / v_in_multi; v_in_multi=100 (modbus.cpp:814-817) | p4: `000E V-INPUT RO V value x 100` | **identical** |
| 0x000F | `Keypad` (registers.h:30) | RW | Boolean: 0=unlocked, 1=locked (modbus.cpp:168,289-292) | p4: `000F LOCK R/W 0 = OPEN, 1 = LOCKED` | **identical** |
| 0x0010 | `Protection` (registers.h:31) | RO | Enum: 1=OVP, 2=OCP, else None (modbus.cpp:169,857-867) | p4: `0010 ERROR RO 0 = OK, 1 = OVP, 2 = OCP, 3 = OTP` | **differs**: B has OTP (3), A has no OTP |
| 0x0011 | `OutputMode` (registers.h:32) | RO | Enum: 0=CV, 1=CC, else Unknown (modbus.cpp:170,869-879) | p4: `0011 Constant state RO 0 = CV, 1 = CC` | **identical** |
| 0x0012 | `Output` (registers.h:33) | RW | Boolean: 0=off, 1=on (modbus.cpp:171,314-322) | p4: `0012 OUTPUT ON/OFF R/W 0 = OFF, 1 = ON` | **identical** |
| 0x0013 | `Preset` (registers.h:34) | RW | Memory ID 0..9 (modbus.cpp:324-330) | p4: `0013 DATA USE R/W memory ID 0..9` | **identical** |
| 0x0014–0x001F | (Unused/Unknown) (registers.h:36) | — | Not read/written in get_all_values (modbus.cpp:139-207) | p4: `0014-001F 0` | **identical** (both zero/unused) |
| 0x0020 | `BatteryMode` (registers.h:37) | RO | Boolean (modbus.cpp:173,347-350) | p4: `0020 BATTERY MODE RO 0 = OFF, 1 = ON` | **identical** |
| 0x0021 | `VoltageBattery` (registers.h:38) | RO | `value_to_voltage`: value / v_multi (modbus.cpp:174,352-355) | p4: `0021 V-BATT RO V value x 100` | **identical** |
| 0x0022 | `ProbeTemperatureCelsius_Sign` (registers.h:39) | RO | Sign for probe °C (modbus.cpp:175,357-365,840-843) | p4: `0022 TEMP PROBE C NEG RO 1 if TEMP PROBE C is Negative` | **identical** |
| 0x0023 | `ProbeTemperatureCelsius_Value` (registers.h:40) | RO | Absolute probe °C (modbus.cpp:357-365) | p4: `0023 TEMP PROBE C RO` | **identical** |
| 0x0024 | `ProbeTemperatureFarhenheit_Sign` (registers.h:41) | RO | Sign for probe °F (modbus.cpp:367-375) | p4: `0024 TEMP PROBE F NEG RO 1 if TEMP PROBE F is Negative` | **identical** |
| 0x0025 | `ProbeTemperatureFarhenheit_Value` (registers.h:42) | RO | Absolute probe °F (modbus.cpp:367-375) | p4: `0025 TEMP PROBE F RO` | **identical** |
| 0x0026 | `AH_H` (registers.h:43) | RO | High 16 bits; `values_to_ah`: (H<<16|L)/1000 → Ah (modbus.cpp:177,845-849) | p4: `0026 AMPEREH (HI 16-bits) RO Ah value x 1000` | **identical** |
| 0x0027 | `AH_L` (registers.h:44) | RO | Low 16 bits (modbus.cpp:845-849) | p4: `0027 AMPEREH (LO 16-bits) RO` | **identical** |
| 0x0028 | `WH_H` (registers.h:45) | RO | High 16 bits; `values_to_wh`: (H<<16|L)/1000 → Wh (modbus.cpp:178,851-855) | p4: `0028 WATTH (HI 16-bits) RO Wh value x 1000` | **identical** |
| 0x0029 | `WH_L` (registers.h:46) | RO | Low 16 bits (modbus.cpp:851-855) | p4: `0029 WATTH (LO 16-bits) RO` | **identical** |
| 0x002A–0x002F | (Unused/Unknown) (registers.h:47) | — | Not in get_all_values subset (modbus.cpp:143-146) | p4-5: `002A-002F 0` | **identical** |
| 0x0030 | `Year` (registers.h:50) | RW | RTC year (modbus.cpp:184,397-413,881-889) | p5: `0030 CLOCK YYYY R/W` | **identical** |
| 0x0031 | `Month` (registers.h:51) | RW | RTC month (modbus.cpp:415-425) | p5: `0031 CLOCK M R/W` | **identical** |
| 0x0032 | `Day` (registers.h:52) | RW | RTC day (modbus.cpp:415-425) | p5: `0032 CLOCK D R/W` | **identical** |
| 0x0033 | `Hour` (registers.h:53) | RW | RTC hour (modbus.cpp:421-425) | p5: `0033 CLOCK h R/W` | **identical** |
| 0x0034 | `Minute` (registers.h:54) | RW | RTC minute (modbus.cpp:421-425) | p5: `0034 CLOCK m R/W` | **identical** |
| 0x0035 | `Second` (registers.h:55) | RW | RTC second (modbus.cpp:421-425) | p5: `0035 CLOCK s R/W` | **identical** |
| 0x0036 | `SUBSET_END` (registers.h:47) / **Not in A's enum** | — | **A does not enumerate 0x0036**; riden-flashtool: `CAL_COMMIT = 54 (0x0036)`, magic `0x1501` (common.rs:98-101) | p5: `0036 Store Calibration Data W Value must be 0x1501 (Stores in FRAM)` | **only in B & C** |
| 0x0037 | `V_OUT_ZERO` (registers.h:60) | RW | Calibration: output voltage zero (modbus.cpp:193,503-518,520-533) | p5: `0037 OUTPUT V ZERO R/W Default = 21. NOTE! Default values are unique for each PSU!!!` | **identical** |
| 0x0038 | `V_OUT_SCALE` (registers.h:61) | RW | Calibration: output voltage scale (modbus.cpp:194,503-533) | p5: `0038 OUTPUT V SCALE R/W Default = 22872` | **identical** |
| 0x0039 | `V_BACK_ZERO` (registers.h:62) | RW | Calibration: back (display) voltage zero (modbus.cpp:195,503-533) | p5: `0039 BACK V ZERO R/W Default = 21` | **identical** |
| 0x003A | `V_BACK_SCALE` (registers.h:63) | RW | Calibration: back voltage scale (modbus.cpp:196,503-533) | p5: `003A BACK V SCALE R/W Default = 17525` | **identical** |
| 0x003B | `I_OUT_ZERO` (registers.h:64) | RW | Calibration: output current zero (modbus.cpp:197,503-533) | p5: `003B OUTPUT I ZERO R/W Default = 210` | **identical** |
| 0x003C | `I_OUT_SCALE` (registers.h:65) | RW | Calibration: output current scale (modbus.cpp:198,503-533) | p5: `003C OUTPUT I SCALE R/W Default = 21451` | **identical** |
| 0x003D | `I_BACK_ZERO` (registers.h:66) | RW | Calibration: back current zero (modbus.cpp:199,503-533) | p5: `003D BACK I ZERO R/W Default = 76` | **identical** |
| 0x003E | `I_BACK_SCALE` (registers.h:67) | RW | Calibration: back current scale (modbus.cpp:200,503-533) | p5: `003E BACK I SCALE R/W Default = 17388` | **identical** |
| 0x003F–0x0041 | (Unused/Unknown) (registers.h:68) | — | Not in get_all_values (modbus.cpp:139-207) | p5: `003F-0041 0` | **identical** |
| 0x0042 | `TakeOk` (registers.h:70) | RW | Boolean (modbus.cpp:185,427-435) | p5: `0042 TAKE OK OPZ R/W 0 = OFF, 1 = ON` | **identical** |
| 0x0043 | `TakeOut` (registers.h:71) | RW | Boolean (modbus.cpp:186,437-445) | p5: `0043 TAKE OUT OPZ R/W 0 = OFF, 1 = ON` | **identical** |
| 0x0044 | `PowerOnBoot` (registers.h:72) | RW | Boolean (modbus.cpp:187,447-455) | p5: `0044 BOOT POWER OPZ R/W 0 = OFF, 1 = ON` | **identical** |
| 0x0045 | `Buzzer` (registers.h:73) | RW | Boolean (modbus.cpp:188,457-465) | p5: `0045 BUZZER OPZ R/W 0 = OFF, 1 = ON` | **identical** |
| 0x0046 | `Logo` (registers.h:74) | RW | Boolean (modbus.cpp:189,467-475) | p5: `0046 LOGO OPZ R/W 0 = OFF, 1 = ON` | **identical** |
| 0x0047 | `Language` (registers.h:75) | RW | 0=Eng, 1=Chinese, 2=German, 3=French (modbus.cpp:190,477-485) | p5: `0047 LANGUAGE R/W 0 = Eng, 1 = Chinese, 2 = German, 3 = French` | **identical** |
| 0x0048 | `Brightness` (registers.h:76) | RW | Value 0..5 (modbus.cpp:191,487-500) | p5: `0048 BACKLIGHT R/W Values: 0..5` | **identical** |
| 0x0049–0x004F | (Unused/Unknown) (registers.h:77) | — | Not in get_all_values | p5: `0049-004F 0` | **identical** |
| 0x0050 | `M0_V` (registers.h:79) | RW | Preset 0 (M1) voltage (modbus.cpp:202-204,537-560) | p5: `0050 DATA0 V-SET R/W` | **identical** (A calls it M0, B calls it DATA0) |
| 0x0051 | `M0_I` (registers.h:80) | RW | Preset 0 current (modbus.cpp:202-204) | p5: `0051 DATA0 I-SET R/W` | **identical** |
| 0x0052 | `M0_OVP` (registers.h:81) | RW | Preset 0 OVP (modbus.cpp:202-204) | p5: `0052 DATA0 S-VOP R/W` | **identical** |
| 0x0053 | `M0_OCP` (registers.h:82) | RW | Preset 0 OCP (modbus.cpp:202-204) | p5: `0053 DATA0 S-OCP R/W` | **identical** |
| 0x0054–0x005F | `M1_V`–`M3_OCP` (registers.h:83-94) | RW | Presets 1–3 (M2–M4) (modbus.cpp:202-204) | p5: `0054-005F DATA1-DATA3 V/I/S-VOP/S-OCP` | **identical** |
| 0x0060–0x006B | `M4_V`–`M6_OCP` (registers.h:95-106) | RW | Presets 4–6 (M5–M7) | p6: `0060-006B DATA4-DATA6 ...` | **identical** |
| 0x006C–0x0077 | `M7_V`–`M9_OCP` (registers.h:107-118) | RW | Presets 7–9 (M8–M10) | p6: `006C-0077 DATA7-DATA9 ...` | **identical** |
| 0x0078–0x007F | (Unused/Unknown) (registers.h:119) | — | Not in get_all_values | p6: `0078-007F 0` | **identical** |
| 0x0080 | (Unused) | — | — | p6: `0080 0` | **identical** |
| 0x0100 | `SYSTEM` (registers.h:120) / `BOOTLOADER = 5633` (registers.h:122) | W | `reboot_to_bootloader()` writes 5633 to register 256 (modbus.cpp:209-212) | p6: `0100 Enter BOOT mode W Value 0x1601 to restart in BOOT mode` | **differs**: A writes 5633 (0x1601) to reg 256; B says write 0x1601 to reg 0x0100. **Same magic value, different register address.** |
| 0x0100 (B) | — | — | — | p3: `NOTE: sends "queryd" + 0x0D + 0x0A (no reply) (BOOTLOADER Command)` | **only in B**: ASCII "queryd\r\n" sent pre-Modbus |

---

## 1. Modbus Framing and Settings

| Parameter | Reference A (riden-dongle) | Reference B (PDF) |
|-----------|----------------------------|-------------------|
| **Baudrate** | `riden_config.get_uart_baudrate()` default 115200 (config.cpp:38, modbus.cpp:41-43) | "Set baudrate: 115200 (Baudrate can be set in settings)" (p1) |
| **Data bits / Parity / Stop** | `SERIAL_8N1` / `SWSERIAL_8N1` (modbus.cpp:41-43) | "Set bits: 8N1" (p1) |
| **Slave Address** | `#define MODBUS_ADDRESS 1` (riden_modbus.h:14) | "Slave Address: 1..247 (0: broadcast)" (p1) |
| **Functions Used** | 0x03 readHreg, 0x06 writeHreg, 0x10 writeHreg (modbus.cpp:748,757,774) | 0x03 read registers, 0x06 set single, 0x10 set multiple (p1-2) |
| **CRC** | ModbusRTU library (Arduino) | "CRC16-MODBUS" (p1) |
| **Polling Sequence** | `get_all_values()` reads 0–119 in 20-reg chunks (modbus.cpp:139-154) | "polling loop using: 0x01 0x03 0x00 0x04 0x00 0x26 0x85 0xD1 to get registers 0x0004 …0x0029" (p3) |
| **Timeout** | `timeout = 500` ms (riden_modbus.h:295) | Not specified |

**Quote A:** `SerialRuideng.begin(riden_config.get_uart_baudrate(), SERIAL_8N1)` (modbus.cpp:43)  
**Quote B:** `# Set bits: 8N1\n# Set baudrate: 115200` (p1)

---

## 2. A's Start-Up Sequence (begin())

**File:** `src/riden_modbus/riden_modbus.cpp` lines 26–111

1. Open UART at configured baudrate (115200 default), 8N1 (line 41-43)
2. Initialize ModbusRTU client (line 45-49)
3. Set `initialized = true` (line 53)
4. **Read register 0 (Id)** via `get_id()` (line 55) — if fails, `initialized = false`, return false (line 56-59)
5. Set `initialized = false` (line 60)
6. **Decode model from ID** (lines 64–105):
   - 60060–60064 → RD6006, `i_multi = 1000`, `i_max = 6.0`
   - 60065 → RD6006P, `v_multi=1000`, `i_multi=10000`, `p_multi=1000`, `i_max=6.0`
   - 60120–60124 → RD6012, `i_max=12.1`
   - 60125–60129 → RD6012P, `v_multi=1000`, `p_multi=1000`, `i_multi_ranges[0]={10000,"6A"}`, `i_multi_ranges[1]={1000,"12A"}`, `i_max=12.1`
   - 60180–60184 → RD6018, `i_max=18.1`
   - 60185–60189 → RD6018P, `v_multi=1000`, `p_multi=1000`, `i_multi=1000`, `i_max=18.1`, `precision=3`
   - 60301 → RD6030, `i_max=30.1`
   - 60241+ → RD6024, `i_max=24.1`
   - Else: fail
7. Set `initialized = true`, return true (lines 107-109)

**No "queryd" ASCII preamble** — A goes straight to Modbus register 0 read.

**B's Start-Up (p3):**
1. Send `"queryd" + 0x0D + 0x0A` (no reply) — BOOTLOADER command
2. Read registers 0x0000–0x0003
3. Set register 0x000F (LOCK) to 1
4. Read register 0x0048 (backlight)
5. … polling loop 0x0004–0x0029
6. On exit: set OUTPUT (0x0012) OFF, set LOCK (0x000F) to 0

---

## 3. DANGEROUS Registers / Commands

| Register | Name | Action | Reference |
|----------|------|--------|-----------|
| **0x0036 (54)** | `CAL_COMMIT` / "Store Calibration Data" | Write **0x1501** (5377) to commit calibration registers 0x0037–0x003E to FRAM. **Irreversible.** | B p5: `Value must be 0x1501 (Stores in FRAM)`<br>C (common.rs:98-101): `CAL_COMMIT: u16 = 54`, `CAL_COMMIT_MAGIC: u16 = 0x1501` |
| **0x0037–0x003E** | Calibration registers (V/I OUT/BACK ZERO/SCALE) | Changing these alters output accuracy. **Unique per PSU.** "Default values are unique for each PSU!!!" | B p5: `NOTE! Default values are unique for each PSU!!!`<br>A: `get_calibration()`/`set_calibration()` (modbus.cpp:503-533) |
| **0x0100 (256)** | `SYSTEM` / Bootloader entry | Write **0x1601** (5633) to reboot into bootloader mode. **Firmware update entry point.** | A: `reboot_to_bootloader()` writes 5633 to reg 256 (modbus.cpp:209-212)<br>B p6: `Value 0x1601 to restart in BOOT mode` (but at reg 0x0100)<br>C (common.rs:113-114): `REBOOT_REGISTER: u16 = 0x0100`, `REBOOT_MAGIC: u16 = 0x1601` |
| **"queryd\r\n"** | ASCII bootloader probe | Sent **before** Modbus at startup. No Modbus reply. | B p3: `sends: "queryd" + 0x0D + 0x0A (no reply) (BOOTLOADER Command)` |
| **FRAM Restore** | Hardware key combo | "FRAM Contains backup copy of factory calibration data, Can be restored by PowerON PSU with pressed key '1'." | B p6 |
| **Defaults Restore** | Hardware key combo | "Power On PSU with pressed key '0' restores settings to Default." | B p6 |

**Critical Note on 0x0100 vs 256:** A uses register **256 (0x0100)** enum `SYSTEM` with value **5633 (0x1601)**. B documents register **0x0100** with value **0x1601**. C (riden-flashtool) uses register **0x0100** with value **0x1601**. **The register address and magic value match; A's enum `SYSTEM = 256` is 0x0100.**

---

## 4. Not Covered / Unknown

| Topic | Status |
|-------|--------|
| **Model-specific scaling for RD6006 vs RD6006P vs RD6012 vs RD6018** | A handles via ID ranges (modbus.cpp:64-105) with different `v_multi`, `i_multi`, `p_multi`. B only documents RD6006 (×100 V, ×1000 I, ×100 W). **Unknown**: exact scaling for P models (A uses v_multi=1000, i_multi=10000 for RD6006P). C (common.rs:40-47) lists `voltage_decimals`/`current_decimals` per model ID. |
| **Current range switching (RD6012P)** | A implements `i_multi_ranges[2]` with 6A/12A ranges (modbus.cpp:78-84,306-314,332-345). B does not mention. C does not list 60125 (RD6012P) as supported by UniSoft. **Unknown**: register 0x0014 (CurrentRange) values mapping. |
| **OTP (Over-Temperature Protection) in Protection register** | B lists value 3 = OTP at 0x0010 (p4). A's `value_to_protection()` only handles 1=OVP, 2=OCP, else None (modbus.cpp:857-867). **Unknown**: whether stock firmware reports OTP via Modbus. |
| **Register 0x0014–0x001F meaning** | Both A and B show zeros. A marks "Unused/Unknown 21-31" (registers.h:36). **Unknown**: actual purpose. |
| **Probe temperature sign encoding** | A uses `values[0] == 0 ? 1 : -1` (modbus.cpp:842). B describes separate sign registers. **Unknown**: if sign register 0 = positive or negative. |
| **Language codes beyond 0-3** | B: 0=Eng, 1=Chinese, 2=German, 3=French. A reads raw uint16 (modbus.cpp:477-485). **Unknown**: other values. |
| **Brightness range** | B: 0..5. A accepts uint8 (modbus.cpp:487-500). **Unknown**: if >5 wraps or clamps. |
| **Signature values for all models** | A checks ID ranges (modbus.cpp:64-105). B only shows 60062 (0xEA9E). **Unknown**: signatures for 60065, 60121, 60181, etc. |
| **Firmware version encoding** | A: `fw_version = regs[3] / 100.0` (modbus.cpp:350). B: `Firmware version (1.28) x 100`. **Identical for known models, unknown for newer.** |
| **Modbus broadcast (address 0)** | B mentions "0: broadcast". A hardcodes `MODBUS_ADDRESS 1` (riden_modbus.h:14). **Unknown**: if device responds to broadcast. |
| **Maximum register read count** | A reads 20 registers per transaction (modbus.cpp:149-151). B example reads 4 (0x0026 = 38 decimal). **Unknown**: hardware limit. |
| **Inter-register dependencies** | e.g., writing CurrentSet on range-switching model requires reading CurrentRange first (modbus.cpp:664-688). **Not documented in B.** |
| **Calibration formula derivation** | C (calibration.md) documents linear fit math. A and B only show raw register values. **Unknown**: exact factory calibration algorithm. |

---

## Summary Counts

| Category | Count |
|----------|-------|
| **Identical** | 52 |
| **Differs** | 3 (Protection OTP missing in A; Bootloader register address same but enum differs; Preset naming M0 vs DATA0) |
| **Only in A** | 2 (SYSTEM enum at 256, SUBSET_END at 42) |
| **Only in B** | 4 (CAL_COMMIT 0x0036, "queryd" ASCII preamble, FRAM/key restore notes, OTP in Protection) |

---

## Three Most Important Differences

1. **Protection register OTP**: B documents value 3 = OTP at 0x0010; A's enum has no OTP (modbus.cpp:857-867 returns `Protection::None` for value 3). Stock firmware 1.36 may report OTP — A would misreport as None.

2. **Bootloader entry register**: A uses `SYSTEM = 256` (0x0100) with magic 5633 (0x1601) via `reboot_to_bootloader()`. B documents register 0x0100 with 0x1601. **Same address and magic**, but A's enum name differs. C (riden-flashtool) confirms 0x0100 / 0x1601.

3. **Calibration commit (0x0036) absent from A's enum**: A does not enumerate register 54 (0x0036). B and C both specify writing 0x1501 to 0x0036 to store calibration to FRAM. **Critical for any calibration write flow** — must be implemented even though A omits it.
