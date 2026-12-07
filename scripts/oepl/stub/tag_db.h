// Host stand-in: only what v2transport.cpp's allow-list code names (that code is not ported and
// not run by the checker).
#pragma once
#include <Arduino.h>
struct tagRecord {
    uint8_t mac[8];
    uint8_t version;
};
struct Config {
    uint8_t lock;
    uint8_t led;
    uint8_t subghzspeed;
};
extern Config config;
extern std::vector<tagRecord*> tagDB;
class TagDBLock {};
