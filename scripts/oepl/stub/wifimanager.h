// Host stand-in for wifimanager.h: segmentedShowIp (serialap.cpp:450-462, segmented tags only).
#pragma once
#include <Arduino.h>
struct WifiManager {
    IPAddress localIP() { return IPAddress(0, 0, 0, 0); }
};
extern WifiManager wm;
