// Host stand-in for TFT_eSPI: a 16-bit sprite (BOARD_HAS_PSRAM, makeimage.cpp:44-45) whose pixels
// the harness fills; readPixel gives the RGB565 colour back.
#pragma once
#include <Arduino.h>
#define TFT_WHITE 0xFFFF
#define TFT_BLACK 0x0000
struct TFT_eSPI {};
struct TFT_eSprite {
    int16_t w = 0, h = 0;
    std::vector<uint16_t> px;
    explicit TFT_eSprite(TFT_eSPI*) {}
    int16_t width() const { return w; }
    int16_t height() const { return h; }
    uint16_t readPixel(int32_t x, int32_t y) const { return px[(size_t)y * w + x]; }
    void setColorDepth(int8_t) {}
    void* createSprite(int16_t ww, int16_t hh) { w = ww; h = hh; px.assign((size_t)w * h, 0); return px.data(); }
    void* getPointer() { return px.data(); }
    int8_t getColorDepth() { return 16; }
    void deleteSprite() {}
    void fillSprite(uint16_t c) { std::fill(px.begin(), px.end(), c); }
    void pushImage(int32_t, int32_t, int32_t, int32_t, uint16_t*) {}
    void setBitmapColor(uint16_t, uint16_t) {}
    void drawRect(int32_t, int32_t, int32_t, int32_t, uint32_t) {}
    void setTextColor(uint16_t, uint16_t) {}
    void setCursor(int16_t, int16_t) {}
    void print(const char*) {}
};
