# OpenEPaperLink Open Points — Answers from Reference (fb76dc8)

## 1. How the S3 AP resets the C6 radio: `APTagReset` and the pins it toggles

**Reference:** `reference/OpenEPaperLink/ESP32_AP-Flasher/src/serialap.cpp:129-148` @ fb76dc8

```cpp
// Reset the tag
void APTagReset() {
    Serial.println("Resetting tag");
    uint8_t powerPins = sizeof(APpowerPins);
    if (powerPins > 0 && APpowerPins[0] == -1)
        powerPins = 0;

#ifdef FLASHER_DEBUG_PROG
    pinMode(FLASHER_DEBUG_PROG, OUTPUT);
    digitalWrite(FLASHER_DEBUG_PROG, HIGH);
#endif
    pinMode(AP_RESET_PIN, OUTPUT);
    digitalWrite(AP_RESET_PIN, LOW);
    vTaskDelay(50 / portTICK_PERIOD_MS);
    powerControl(false, (uint8_t*)APpowerPins, powerPins);
    vTaskDelay(300 / portTICK_PERIOD_MS);
    powerControl(true, (uint8_t*)APpowerPins, powerPins);
    vTaskDelay(100 / portTICK_PERIOD_MS);
    digitalWrite(AP_RESET_PIN, HIGH);
    vTaskDelay(100 / portTICK_PERIOD_MS);
}
```

- **Reset pin:** `AP_RESET_PIN` = `FLASHER_AP_RESET` (board-defined, e.g. GPIO for the AP's reset line)
- **Power pins:** `APpowerPins` = `FLASHER_AP_POWER` array (board-defined, one or more GPIOs controlling AP power)
- **Sequence:** Assert reset LOW → 50 ms → cut power → 300 ms → restore power → 100 ms → release reset HIGH → 100 ms

**UART-only reset path?** **Not found in reference.** The C6 firmware sends `RES>` at boot (see point 2) and responds to `RDY?` with `ACK>`, but no command triggers a reset. The only reset path is the hardware one above (`APTagReset`), also used by the modem-stuck watchdog (`serialap.cpp:762`).

**Not needed for us:** "The radio goes back to ASCII at 115200 baud when it has received no valid frame for 5 s, so a restarted S3 finds it without a reset." (`reference/OpenEPaperLink/docs/design/radio-protocol-v2.md:47`; `main.c:128` `#define V2_LINK_LOST_MS 5000`).

---

## 2. `RES>` at boot: where the C6 sends it, and what the S3 does on receipt

**C6 sends `RES>`:** `reference/OpenEPaperLink/ARM_Tag_FW/OpenEPaperLink_esp32_C6_AP/main/main.c:933` @ fb76dc8

```cpp
    pr("RES>");
    pr("RDY>");
```

`pr` is `#define pr uart_printf` from `second_uart.h:18`, which writes to UART1 (the link to the S3).

**S3 (ESP32_AP-Flasher) handles it:** `reference/OpenEPaperLink/ESP32_AP-Flasher/src/legacytransport.cpp:399-401` @ fb76dc8

```cpp
            if (strncmp(cmdbuffer, "RES>", 4) == 0) {
                addRXQueue(NULL, 0, RX_CMD_RSET);
            }
```

This queues a `RX_CMD_RSET` command. The command processor (`serialap.cpp:258-268`) handles it:

```cpp
                    case RX_CMD_RSET:
                        Serial.println("AP did reset, resending pending\r\n");
                        refreshAllPending();
                        if (apInfo.version == 0) {
                            // right after the S3 started, the radio's type is not known yet, and the SCP
                            // payload size depends on it (see sendChannelPower)
                            sendGetInfo();
                            vTaskDelay(200 / portTICK_PERIOD_MS);
                        }
                        sendChannelPower(&curChannel);
                        break;
```

Effect: logs "AP did reset", re-sends all pending data to the radio, fetches radio info if version unknown, then re-applies channel/power config.

---

## 3. `dither` when the tag type file has no such key

**Tag type files (e.g. 57.json, 58.json, 69.json) do not contain a `dither` key.** Verified by reading all three files.

**Default used in code:** `reference/OpenEPaperLink/ESP32_AP-Flasher/src/contentmanager.cpp:278` @ fb76dc8

```cpp
    imgParam imageParams;
    ...
    imageParams.dither = 2;
```

Value **2** = ordered dithering (per `colorquant.h`: "0 none, 1 Burkes error diffusion, 2 ordered").

**Web UI upload default:** `reference/OpenEPaperLink/ESP32_AP-Flasher/src/web.cpp:1163` @ fb76dc8

```cpp
    uint8_t dither = 1;
    if (request->hasParam("dither", true)) {
        dither = request->getParam("dither", true)->value().toInt();
    }
```

The web UI defaults to **1** (Burkes error diffusion) for manual uploads, but the automatic content pipeline uses **2**.

---

## 4. GPIOs the C6 AP firmware uses for its UART to the AP, and whether a build option moves it to UART0 or USB-serial-JTAG

**UART peripheral:** Hardcoded to **UART1** in `second_uart.c:49`:

```cpp
    ESP_ERROR_CHECK(uart_driver_install(1, RX_BUF_SIZE, TX_BUF_SIZE, 20, &uart0_queue, 0));
```

**GPIO pins by hardware profile** (`second_uart.h:20-40` @ fb76dc8):

| Profile | TX GPIO | RX GPIO | Notes |
|---------|---------|---------|-------|
| Default | 3 | 2 | |
| 4inchAP | 16 | 17 | UART0's pins; the `uart0` prebuilt bin |
| LILYGO | 24 | 23 | |
| PoE-AP | 5 | 18 | |
| ELECROW_C6 | 0 | 1 | These are UART0 pins, but code still uses UART1 peripheral |
| THREAD_BR | 4 | 5 | "board's reserved link to the S3 (S3 GPIO5/4); UART0 stays for flashing" |
| Custom | `CONFIG_OEPL_HARDWARE_UART_TX` | `CONFIG_OEPL_HARDWARE_UART_RX` | Set via menuconfig |

**Build option to move it?** The peripheral stays UART1 (`second_uart.c:49`), but the `4inchAP` profile puts it on TX 16 / RX 17 (`Kconfig.projbuild:41-48`), the C6's UART0 pins; prebuilt as `binaries/ESP32-C6/OpenEPaperLink_esp32_C6uart0.bin`. "On shared-UART boards the ROM text and the protocol share one line pair." (`reference/OpenEPaperLink/docs/design/radio-selftest.md:27`). Upstream: "built, not tested on hardware" (`reference/OpenEPaperLink/docs/design/radio-protocol-v2.md:179`). No USB-serial-JTAG option.

---

## 5. Tag type files 57, 58 and 69 — full content verbatim

### 57.json (`resources/tagtypes/57.json`)

```json
{
	"version": 3,
	"name": "TLSR BWR 1.54\"",
	"width": 200,
	"height": 200,
	"rotatebuffer": 1,
	"bpp": 2,
	"colortable": {
		"white": [255, 255, 255],
		"black": [0, 0, 0],
		"red": [255, 0, 0]
	},
	"shortlut": 2,
	"zlib_compression": "27",
	"options": [ "button" ],
	"contentids": [ 22, 23, 1, 2, 3, 4, 5, 7, 10, 14, 17, 18, 19, 20, 21],
	"template": {
		"1": {
			"weekday": [ 100, 5, "Signika-SB.ttf", 40 ],
			"month": [ 100, 145, "Signika-SB.ttf", 40 ],
			"day": [ 100, 35, "Signika-SB.ttf", 110 ]
		},
		"2": {
			"fonts": [ "Signika-SB.ttf", 150, 110, 80, 60, 50, 40 ],
			"xy": [ 76, 65 ]
		},
		"4": {
			"location": [ 10, 170, "Signika-SB.ttf", 40 ],
			"wind": [ 180, 10, "Signika-SB.ttf", 60 ],
			"temp": [ 10, 10, "Signika-SB.ttf", 100],
			"icon": [ 75, 26, 70, 10 ],
			"dir": [ 150, -12, 40 ],
			"umbrella": [ 125, 110, 30 ]
		},
		"10": {
			"title": [ 76, 15, "t0_14b_tf" ],
			"pos": [ 76, 20 ]
		},
		"21": [
			{ "text": [ 2, 5, "OpenEpaperLink", "bahnschrift20", 1, 0, 0 ] },
			{ "text": [ 2, 25, "Access Point", "bahnschrift20", 1, 0, 0 ] },
			{ "text": [ 3, 65, "IP address:", "glasstown_nbp_tf", 2, 0, 0 ] },
			{ "text": [ 10, 80, "{ap_ip}", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 3, 95, "Channel:", "glasstown_nbp_tf", 2, 0, 0 ] },
			{ "text": [ 10, 110, "{ap_ch}", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 3, 125, "Tag count:", "glasstown_nbp_tf", 2, 0, 0 ] },
			{ "text": [ 10, 140, "{ap_tagcount}", "t0_14b_tf", 1, 0, 0 ] }
		]
	}
}
```

### 58.json (`resources/tagtypes/58.json`)

```json
{
	"version": 3,
	"name": "TLSR BW 2.13\"",
	"width": 256,
	"height": 128,
	"rotatebuffer": 1,
	"bpp": 1,
	"colors": 2,
	"colortable": {
	  "white": [255, 255, 255],
	  "black": [0, 0, 0],
	  "red": [255, 0, 0]
	},
	"shortlut": 0,
	"zlib_compression": "27",
	"options": ["led"],
	"contentids": [ 22, 23, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 16, 17, 18, 19, 20 ],

	"template": {
		"1": {
			"weekday": [ 148, -3, "Signika-SB.ttf", 60 ],
			"date": [ 148, 65, "Signika-SB.ttf", 48 ]
		},
		"2": {
			"fonts": [ "Signika-SB.ttf", 150, 150, 150, 120, 100, 80 ],
			"xy": [ 148, 53 ]
		},
		"16": {
			"location": [ 5, 5, "fonts/bahnschrift30" ],
			"title": [ 247, 11, "glasstown_nbp_tf" ],
			"cols": [ 1, 125, 12, "glasstown_nbp_tf" ],
			"bars": [ 5, 111, 10 ]
		},
		"4": {
			"location": [10, 5, "fonts/bahnschrift30"],
			"wind": [245, 5, "fonts/bahnschrift30"],
			"temp": [20, 55, "fonts/bahnschrift70"],
			"icon": [235, 20, 70, 2],
			"dir": [210, -12, 40],
			"umbrella": [175, -50, 25]
		},
		"8": {
			"location": [5, 12, "t0_14b_tf"],
			"column": [5, 59],
			"day": [30, 18, "fonts/twcondensed20", 41, 108],
			"icon": [30, 55, 30],
			"wind": [18, 26],
			"line": [20, 128]
		},
		"9": {
			"title": [ 2, 0, "bahnschrift20.vlw", 25 ],
			"items": 8,
			"line": [ 1, 25, "REFSAN12.vlw" ],
			"desc": [ 0, 5, "", 1 ]
		},
		"10": {
			"title": [149, 5, "fonts/bahnschrift20"],
			"pos": [149, 27]
		},
		"11": {
			"mode": 0,
			"days": 1,
			"title": [5, 2, "fonts/bahnschrift20"],
			"date": [290, 2],
			"items": 7,
			"red": [0, 21, 296, 14],
			"line": [5, 32, 15, "t0_14b_tf", 50]
		},
		"21": [
			{ "text": [ 5, 5, "OpenEpaperLink AP", "bahnschrift20", 1, 0, 0 ] },
			{ "text": [ 5, 50, "IP address:", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 120, 50, "{ap_ip}", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 5, 70, "Channel:", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 120, 70, "{ap_ch}", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 5, 90, "Tag count:", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 120, 90, "{ap_tagcount}", "t0_14b_tf", 1, 0, 0 ] }
		]
	}
}
```

### 69.json (`resources/tagtypes/69.json`)

```json
{
	"version": 4,
	"name": "TLSR BW 2.13\"",
	"width": 250,
	"height": 136,
	"rotatebuffer": 1,
	"bpp": 1,
	"colortable": {
		"white": [ 255, 255, 255 ],
		"black": [ 0, 0, 0 ]
	},
	"shortlut": 0,
	"zlib_compression": "27",
	"options": [ "led" ],
	"contentids": [ 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 16, 17, 19, 20, 21, 22, 23, 27, 29 ],

	"template": {
		"1": {
			"weekday": [ 128, 3, "Signika-SB.ttf", 50 ],
			"date": [ 128, 62, "Signika-SB.ttf", 40 ]
		},
		"2": {
			"fonts": [ "Signika-SB.ttf", 150, 150, 150, 115, 90, 70 ],
			"xy": [ 128, 53 ]
		},
		"16": {
			"location": [ 7, 15, "t0_14b_tf" ],
			"title": [ 210, 11, "glasstown_nbp_tf" ],
			"cols": [ 4, 121, 10, "glasstown_nbp_tf" ],
			"bars": [ 10, 110, 8 ]
		},
		"4": {
			"location": [ 5, 3, "fonts/bahnschrift30" ],
			"wind": [ 245, 3, "fonts/bahnschrift30" ],
			"temp": [ 10, 60, "fonts/bahnschrift70" ],
			"icon": [ 240, 20, 70, 2 ],
			"dir": [ 210, -12, 40 ],
			"umbrella": [ 175, -50, 25 ]
		},
		"8": {
			"location": [ 5, 12, "t0_14b_tf" ],
			"column": [ 5, 51 ],
			"day": [ 28, 18, "fonts/twcondensed20", 41, 108 ],
			"icon": [ 28, 55, 30 ],
			"wind": [ 18, 26 ],
			"line": [ 20, 128 ]
		},
		"9": {
			"title": [ 8, 2, "bahnschrift20.vlw", 25 ],
			"items": 5,
			"line": [ 8, 25, "REFSAN12.vlw" ],
			"desc": [ 0, 5, "", 1 ]
		},
		"10": {
			"title": [ 128, 2, "calibrib16.vlw" ],
			"pos": [ 128, 16 ]
		},
		"11": {
			"mode": 0,
			"days": 1,
			"title": [ 10, 2, "fonts/bahnschrift20" ],
			"date": [ 245, 2 ],
			"items": 7,
			"red": [ 0, 21, 256, 14 ],
			"line": [ 10, 32, 15, "t0_14b_tf", 50 ]
		},
		"21": [
			{ "text": [ 10, 5, "OpenEpaperLink AP", "bahnschrift20", 1, 0, 0 ] },
			{ "text": [ 10, 50, "IP address:", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 110, 50, "{ap_ip}", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 10, 70, "Channel:", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 110, 70, "{ap_ch}", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 10, 90, "Tag count:", "t0_14b_tf", 1, 0, 0 ] },
			{ "text": [ 110, 90, "{ap_tagcount}", "t0_14b_tf", 1, 0, 0 ] }
		],
		"27": {
			"bars": [ 26, 216, 80, 20 ],
			"time": [ "tahoma9.vlw" ],
			"yaxis": [ "tahoma9.vlw", 6, 6 ],
			"head": [ "bahnschrift20.vlw" ]
		}
	}
}
```