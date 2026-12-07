// Host stand-in for tag_db.h: what v2transport.cpp's allow-list code and serialap.cpp name. The
// allow-list is not run; config.led and config.lock have the defaults of tag_db.cpp:389, :396.
#pragma once
#include <Arduino.h>
struct tagRecord {
    uint8_t mac[8];
    uint8_t version;
    static tagRecord* findByMAC(const uint8_t*) { return nullptr; }
};
#define RUNSTATUS_STOP 0
#define RUNSTATUS_RUN 2
struct Config {
    uint8_t lock;
    uint8_t led;
    uint8_t subghzspeed;
    volatile uint8_t runStatus;
};
extern Config config;
extern std::vector<tagRecord*> tagDB;
class TagDBLock {};
enum BleFamily : uint8_t { BLE_FAMILY_NONE = 0 };
inline BleFamily tagBleFamily(const uint8_t*, const tagRecord*) { return BLE_FAMILY_NONE; }
