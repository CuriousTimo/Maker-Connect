// Host stand-in for TJpg_Decoder: jpg2buffer is not run (the harness hands spr2buffer the sprite)
#pragma once
#include <Arduino.h>
#include <FS.h>
struct TJpgStub {
    void setSwapBytes(bool) {}
    void setJpgScale(int) {}
    void setCallback(bool (*)(int16_t, int16_t, uint16_t, uint16_t, uint16_t*)) {}
    void getFsJpgSize(uint16_t*, uint16_t*, const String&, fs::FS&) {}
    void drawFsJpg(int, int, const String&, fs::FS&) {}
    void getJpgSize(uint16_t*, uint16_t*, const uint8_t*, size_t) {}
    void drawJpg(int, int, const uint8_t*, size_t) {}
};
inline TJpgStub TJpgDec;
