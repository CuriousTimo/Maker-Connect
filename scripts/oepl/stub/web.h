// Host stand-in for web.h. wsErr: named by the allow-list code (not run). wsSendSysteminfo: called
// by setAPstate (serialap.cpp:125); the harness prints the AP state there.
#pragma once
#include <Arduino.h>
inline void wsErr(const String&) {}
void wsSendSysteminfo();
