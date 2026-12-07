// Host stand-in for leds.h: the AP's LEDs are not ported (serialap.cpp calls these only).
#pragma once
#include <Arduino.h>
inline void quickBlink(uint8_t) {}
inline void addFadeMono(uint8_t) {}
