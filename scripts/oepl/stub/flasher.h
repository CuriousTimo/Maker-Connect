// Host stand-in for flasher.h: flashing the radio is not ported. Under C6_OTA_FLASHING, APTask
// (serialap.cpp:591-604, 619-655) does not call these; they only have to link.
#pragma once
#include <Arduino.h>
inline uint16_t getAPUpdateVersion(uint8_t) { return 0; }
inline bool checkForcedAPFlash() { return false; }
inline bool doForcedAPFlash() { return false; }
inline bool doAPFlash() { return false; }
inline bool doAPUpdate(uint8_t) { return false; }
inline void flashCountDown(uint8_t) {}
