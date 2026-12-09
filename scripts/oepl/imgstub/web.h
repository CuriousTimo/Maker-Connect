// Host stand-in for web.h (makeimage.cpp's wsErr; nothing of the web UI runs)
#pragma once
#include <Arduino.h>
inline void wsErr(const String& s) {
    std::string t = "wsErr " + s + "\r\n";
    logBytes((const uint8_t*)t.data(), t.size());
}
inline void wsLog(const String&) {}
