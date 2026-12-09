// Runs OpenEPaperLink's own ESP32_AP-Flasher/src/makeimage.cpp (with include/colorquant.h) and
// lib/miniz-oepl, fb76dc8, unchanged, on the host, and the lines of tag_db.cpp (getHwType) and
// contentmanager.cpp (drawNew) that scripts/oepl-image-check.py cuts out of them, driven by the same
// cases as crates/oepl/examples/image_check.rs. CC BY-NC-SA 4.0 as the code it runs.
//
// One case per process, on stdin: HWTYPE SWVER INVERT ROTATE LUT LASTFULLUPDATE NOW W H CONFIG
// then W*H RGB565 pixels as 4 hex digits each, row by row. CONFIG is the tag's modecfgjson.
// Output: "log ..." per line to the log port, then the file, data type, argument, nextupdate and
// lastfullupdate.
#include <Arduino.h>
#include <FS.h>
#include <TFT_eSPI.h>
#include <makeimage.h>
#include <storage.h>
#include <tag_db.h>

#include <iostream>
#include <unordered_map>

#include "commstructs.h"

LogPort Serial;
std::vector<uint8_t> harnessFile;
static fs::FS fsys;
fs::FS* contentFS = &fsys;
SemaphoreHandle_t fsMutex = (void*)1;
Config config = {};
// contentmanager.cpp:274 calls getColor (content/content_draw.inl:284); highlightColor is not used
// by spr2buffer for bpp 1 and 2
uint16_t getColor(const String&) { return 0; }

void logBytes(const uint8_t* p, size_t n) {
    std::string e;
    char b[5];
    for (size_t i = 0; i < n; i++) {
        uint8_t c = p[i];
        if (c == '\r') e += "\\r";
        else if (c == '\n') e += "\\n";
        else if (c >= 0x20 && c < 0x7F && c != '\\') e += (char)c;
        else { snprintf(b, sizeof b, "\\x%02x", c); e += b; }
    }
    printf("log %s\n", e.c_str());
}

// tag_db.cpp:21, :465
std::unordered_map<int, HwType> hwdata = {};
static SemaphoreHandle_t hwdataMutex = xSemaphoreCreateMutex();
// getHwType, tag_db.cpp:473-541
#include GETHWTYPE_INC

extern TFT_eSprite spr;  // makeimage.cpp:28

static void drawNew(tagRecord* taginfo, time_t now, String filename) {
    // drawNew, contentmanager.cpp: the lines named in scripts/oepl-image-check.py; jpg2buffer
    // (:383-387) is the call of spr2buffer on the sprite the harness filled
#include DRAWNEW_HEAD_INC
    spr2buffer(spr, filename, imageParams);
#include DRAWNEW_TAIL_INC
    printf("datatype %02x arg %02x nextupdate %u lastfullupdate %u\n", imageParams.dataType, *((uint8_t*)&arg),
           taginfo->nextupdate, taginfo->lastfullupdate);
}

int main() {
    unsigned hw, swver, invert, rotate, lut;
    long long lastfull, now;
    int w, h;
    std::string cfg;
    std::cin >> hw >> swver >> invert >> rotate >> lut >> lastfull >> now >> w >> h >> cfg;
    spr.createSprite(w, h);
    for (int i = 0; i < w * h; i++) {
        std::string px;
        std::cin >> px;
        spr.px[i] = (uint16_t)strtoul(px.c_str(), nullptr, 16);
    }
    tagRecord t;
    t.hwType = hw;
    t.tagSoftwareVersion = swver;
    t.invert = invert;
    t.rotate = rotate;
    t.lut = lut;
    t.lastfullupdate = (uint32_t)lastfull;
    t.modeConfigJson = cfg == "-" ? "" : cfg;
    harnessFile.clear();
    drawNew(&t, (time_t)now, "/temp/tag.raw");
    printf("file ");
    for (uint8_t c : harnessFile) printf("%02x", c);
    printf("\n");
}
