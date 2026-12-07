// Host stand-in for the Arduino/FreeRTOS calls of OpenEPaperLink's v2transport.cpp, so the
// reference's own file compiles unchanged on the host (scripts/oepl-audit-check.py). The clock, the
// radio's serial port and the log port are the harness's fakes (scripts/oepl/harness.cpp).
#pragma once
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

uint32_t millis();
void vTaskDelay(uint32_t ticks);  // the clock forward, then one pass of rxSerialTask
#define portTICK_PERIOD_MS 1
#define portMAX_DELAY 0xFFFFFFFFu
typedef void* SemaphoreHandle_t;
inline SemaphoreHandle_t xSemaphoreCreateMutex() { return (void*)1; }
inline bool xSemaphoreTake(SemaphoreHandle_t, uint32_t) { return true; }
inline bool xSemaphoreGive(SemaphoreHandle_t) { return true; }

class String : public std::string {
   public:
    String(const char* s = "") : std::string(s) {}
};
struct IPAddress {
    IPAddress(int, int, int, int) {}
};

void logBytes(const uint8_t* p, size_t n);
struct LogPort {
    void print(const char* s) { logBytes((const uint8_t*)s, strlen(s)); }
    void write(const uint8_t* p, size_t n) { logBytes(p, n); }
    void printf(const char* f, ...) __attribute__((format(printf, 2, 3))) {
        char b[512];
        va_list a;
        va_start(a, f);
        int n = vsnprintf(b, sizeof b, f, a);
        va_end(a);
        logBytes((const uint8_t*)b, (size_t)n);
    }
};
struct RadioPort {
    void write(const uint8_t* p, size_t n);
    int available();
    uint8_t read();
};
extern LogPort Serial;
extern RadioPort Serial1;
